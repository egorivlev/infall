//! `sendMove` (docs/specs/team-move.md, Contract C; docs/specs/desktop.md, "Sending a move
//! from disk"): the app itself sends the Workspace file of a move to the Team server, with the
//! import ticket the page got there, so the file never goes through the page. No Tauri types.
//!
//! The file is read as it goes out, a buffer at a time. What the move counts as is kept in
//! step with that ([`Stage`], [`News`]): sent from the first byte, and what it was before again
//! when the request ends before the last one, since a server that never had the whole file
//! cannot have the Workspace. Once the whole file has gone, the server's answer says what
//! became of it, also when the page that asked is gone; without one it stays unknown.
//!
//! Why the connection is watched ([`Line`], [`Raw`]). `ureq` writes a request's whole body
//! before it reads anything. A server that refuses in the middle answers and hangs up, and
//! then the next write fails and the answer would be lost with it, or gigabytes would go to a
//! server that stopped listening. So the app asks before the first byte (`Expect:
//! 100-continue`: most refusals come here, and nothing is sent), and looks for an answer now
//! and then while the file goes, and once more when it cannot write. How the connection is
//! made is `ureq`'s own, as for the health check.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use infall_claude_driver::Secret;
use serde::Serialize;
use serde_json::Value;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::time::Duration as Wait;
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, NextTimeout, RustlsConnector,
    TcpConnector, Transport,
};

use crate::address;
use crate::transfer::NOT_READ;
use crate::workspaces::host_name;

const IMPORT_PATH: &str = "/api/workspace/import";
/// The longest answer read: a list of some ten thousand Members.
const MAX_ANSWER_BYTES: u64 = 1024 * 1024;
/// How often the page is told how much has gone.
const TELL_EVERY: Duration = Duration::from_millis(200);
/// How long one look for an early answer waits; the first, right after "go on" and before
/// anything is sent; and the last, when a write failed. The first is long because a proxy
/// says "go on" for the server behind it, whose refusal comes a moment later.
const LOOK: Duration = Duration::from_millis(1);
const FIRST_LOOK: Duration = Duration::from_millis(300);
const LAST_LOOK: Duration = Duration::from_secs(1);

/// What the server answered. `body` is `null` when there was none that is JSON, or it was cut
/// short or longer than [`MAX_ANSWER_BYTES`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

impl Answer {
    /// What it says about a file that went out whole, if it is the server's own word: its
    /// answer to an import, or its refusal (docs/specs/api.md, §4 and §19). A `5xx` is neither,
    /// also with the server's own words: it may have failed after it had brought the file in.
    /// Anything else comes from what stands in between, and may mean that the server is still
    /// at it.
    fn says(&self) -> Option<News> {
        let taken = (200..300).contains(&self.status) && self.body["members"].is_array();
        match self.body["error"]["code"].as_str() {
            _ if taken => Some(News::Arrived),
            Some("not_empty") if self.status == 409 => Some(News::NotEmpty),
            Some(_) if (400..500).contains(&self.status) => Some(News::NotThere),
            _ => None,
        }
    }
}

/// Why there is no answer: a sentence, and whether the whole file went out all the same, so
/// that the server may have the Workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoAnswer {
    pub message: String,
    pub sent: bool,
}

impl NoAnswer {
    pub fn not_sent(message: impl Into<String>) -> NoAnswer {
        NoAnswer {
            message: message.into(),
            sent: false,
        }
    }

    /// The app itself failed on the way, and cannot say how far it had come.
    pub fn not_known() -> NoAnswer {
        NoAnswer {
            message: "Something went wrong while the file was sent: it is not known whether the \
                      workspace arrived."
                .to_owned(),
            sent: true,
        }
    }

    fn stopped() -> NoAnswer {
        NoAnswer::not_sent("The sending was stopped before the whole file had gone.")
    }
}

/// How long a sending waits, for what. There is no limit on the whole: 8 GB take hours on a
/// slow line.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// For a connection.
    pub connect: Duration,
    /// For the server to ask for the file or refuse it, before it is sent anyway.
    pub go_ahead: Duration,
    /// While the file goes: how long nothing at all may move.
    pub idle: Duration,
    /// For the answer once the whole file has gone: the server reads and checks it then.
    pub answer: Duration,
    /// How often to look whether the server has answered before it had the whole file.
    pub look_every: Duration,
}

pub const LIMITS: Limits = Limits {
    connect: Duration::from_secs(30),
    go_ahead: Duration::from_secs(3),
    idle: Duration::from_secs(120),
    answer: Duration::from_secs(30 * 60),
    // Windows may round the shortest wait up to half a second.
    look_every: if cfg!(windows) {
        Duration::from_secs(5)
    } else {
        Duration::from_millis(250)
    },
};

/// What becomes known of the move while its file is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// The first byte is about to go. When this cannot be noted, nothing goes.
    Going,
    /// The last one is: from here on the server may have the Workspace. When this cannot be
    /// noted, the last one does not go.
    Whole,
    /// The server said that it has the Workspace.
    Arrived,
    /// The server cannot have this file, or said that it did not take it.
    NotThere,
    /// As [`News::NotThere`], because it has a Workspace already: that may be this one, if it
    /// was sent before.
    NotEmpty,
}

/// Notes it.
pub type Note = Box<dyn Fn(News) -> Result<(), String> + Send + Sync>;
/// Told how much has gone, of how much.
pub type Progress = Box<dyn Fn(u64, u64) + Send + Sync>;

/// What is sent, and where.
pub struct Parcel {
    pub file: File,
    pub size: u64,
    /// The server, as `address::parse_server_address` returns it.
    pub origin: String,
    pub ticket: Secret,
    pub note: Note,
    pub progress: Progress,
}

/// The import ticket the page gave, which goes into one header and nowhere else.
pub fn ticket(text: String) -> Result<Secret, NoAnswer> {
    let plausible = !text.is_empty() && text.len() <= 512;
    if plausible && text.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(Secret::new(text))
    } else {
        Err(NoAnswer::not_sent(
            "The file could not be sent: the server's permission for it makes no sense. Try again.",
        ))
    }
}

/// How far a sending has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing of the file has gone.
    Ready,
    /// Some of it has: the move counts as sent.
    Going,
    /// The last of it has been handed to the connection: nothing stops it any more.
    Whole,
    /// Stopped before that.
    Stopped,
    /// Its move was cancelled after that: its answer says nothing any more.
    Forgotten,
    /// Answered, or failed.
    Over,
}

struct State {
    stage: Stage,
    /// The connection, to end it when the sending is stopped.
    line: Option<ureq::Agent>,
    note: Option<Note>,
}

impl State {
    /// When it cannot be noted the move stays sent, and the page asks the server.
    fn note(&self, news: News) {
        if let Some(note) = &self.note {
            let _ = note(news);
        }
    }
}

/// One sending, from the page's call to the server's answer.
pub struct Sending {
    /// The page's name for it.
    id: String,
    state: Mutex<State>,
}

impl Sending {
    pub fn new(id: String) -> Arc<Sending> {
        Arc::new(Sending {
            id,
            state: Mutex::new(State {
                stage: Stage::Ready,
                line: None,
                note: None,
            }),
        })
    }

    fn stage(&self) -> Stage {
        self.state.lock().unwrap().stage
    }

    /// Ends the request, unless the whole file has gone. Whether it was in time: then the
    /// server cannot have the Workspace, and the move is as it was before, at once.
    pub fn stop(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        match state.stage {
            Stage::Stopped => return true,
            Stage::Whole | Stage::Forgotten | Stage::Over => return false,
            Stage::Going => state.note(News::NotThere),
            Stage::Ready => {}
        }
        state.stage = Stage::Stopped;
        if let Some(line) = state.line.take() {
            // Also out of a write that waits for a server that does not read.
            line.shutdown();
        }
        true
    }

    /// The move was cancelled: the request is ended wherever it is. If the whole file has gone
    /// the server may bring it in all the same.
    pub fn forget(&self) {
        if self.stop() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.stage == Stage::Whole {
            state.stage = Stage::Forgotten;
            state.note = None;
            if let Some(line) = state.line.take() {
                line.shutdown();
            }
        }
    }

    /// Sends the file and waits for the answer. Blocking, for as long as that takes.
    pub fn send(self: &Arc<Self>, parcel: Parcel, limits: &Limits) -> Result<Answer, NoAnswer> {
        self.send_over(parcel, limits, RustlsConnector::default())
    }

    /// [`Sending::send`] over the encryption `tls`.
    fn send_over(
        self: &Arc<Self>,
        parcel: Parcel,
        limits: &Limits,
        tls: impl Connector<Raw>,
    ) -> Result<Answer, NoAnswer> {
        let trip = Arc::new(Trip {
            sending: self.clone(),
            size: parcel.size,
            gone: AtomicU64::new(0),
            answered: AtomicBool::new(false),
            broken: AtomicBool::new(false),
            why_broken: Mutex::new(None),
            failure: Mutex::new(None),
            progress: parcel.progress,
            told: Mutex::new(None),
            look_every: limits.look_every,
        });
        let config = address::client()
            .timeout_resolve(Some(limits.connect))
            .timeout_connect(Some(limits.connect))
            .timeout_send_request(Some(limits.idle))
            .timeout_await_100(Some(limits.go_ahead))
            .timeout_per_write(Some(limits.idle))
            .timeout_recv_response(Some(limits.answer))
            .timeout_recv_body(Some(limits.idle))
            .build();
        // What `ureq` does by itself (a proxy's tunnel, or a socket; then TLS), and `Raw` and
        // `Line` around the TLS.
        let connector =
            ().chain(ConnectProxyConnector::default())
                .chain(TcpConnector::default())
                .chain(Under(trip.clone()))
                .chain(tls)
                .chain(Watched(trip.clone()));
        let agent = ureq::Agent::with_parts(config, connector, DefaultResolver::default());
        {
            let mut state = self.state.lock().unwrap();
            if state.stage != Stage::Ready {
                return Err(NoAnswer::stopped());
            }
            state.line = Some(agent.clone());
            state.note = Some(parcel.note);
        }

        let mut body = Body {
            file: parcel.file,
            read: 0,
            trip: trip.clone(),
        };
        // Once, and never again by itself, whatever comes of it: the server takes a ticket once.
        let response = agent
            .post(format!("{}{IMPORT_PATH}", parcel.origin))
            .header("Origin", &parcel.origin)
            .header("X-Infall-Request", "1")
            .header("X-Infall-Import-Ticket", parcel.ticket.expose())
            .header("Accept", "application/json")
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", parcel.size.to_string())
            .header("Expect", "100-continue")
            .send(ureq::SendBody::from_reader(&mut body));
        let answer = response.map(|mut response| {
            let body = response.body_mut().with_config().limit(MAX_ANSWER_BYTES);
            let body = body.read_to_vec().ok();
            Answer {
                status: response.status().as_u16(),
                body: body
                    .and_then(|body| serde_json::from_slice(&body).ok())
                    .unwrap_or(Value::Null),
            }
        });
        self.end(answer, &trip, &parcel.origin)
    }

    /// What the request came to, and what the move counts as from now on.
    fn end(
        &self,
        answer: Result<Answer, ureq::Error>,
        trip: &Trip,
        origin: &str,
    ) -> Result<Answer, NoAnswer> {
        let mut state = self.state.lock().unwrap();
        state.line = None;
        let stage = state.stage;
        match stage {
            Stage::Stopped => return Err(NoAnswer::stopped()),
            Stage::Forgotten => {
                return Err(NoAnswer {
                    message: "The move was cancelled after the whole file had gone.".to_owned(),
                    sent: true,
                });
            }
            _ => state.stage = Stage::Over,
        }
        let all_gone = trip.gone.load(Ordering::Acquire) == trip.size;
        let may_have_it = stage == Stage::Whole && (all_gone || answer.is_ok());
        let news = match (&answer, stage) {
            (Ok(answer), Stage::Whole) => answer.says(),
            // It never had the whole file, so it matters only whether it has another one.
            (Ok(answer), _) if answer.says() == Some(News::NotEmpty) => Some(News::NotEmpty),
            (_, Stage::Ready) => None,
            _ if may_have_it => None,
            _ => Some(News::NotThere),
        };
        if let Some(news) = news {
            state.note(news);
        }
        drop(state);

        let error = match answer {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        if let Some(message) = trip.failure.lock().unwrap().take() {
            return Err(NoAnswer::not_sent(message));
        }
        let host = host_name(origin);
        if may_have_it {
            return Err(NoAnswer {
                message: format!(
                    "The whole file was sent, but {host} did not answer: it is not known \
                     whether the workspace arrived."
                ),
                sent: true,
            });
        }
        Err(NoAnswer::not_sent(match (stage, error) {
            (Stage::Ready, _) => format!(
                "{host} could not be reached, so nothing was sent. Check the connection and try \
                 again."
            ),
            (_, ureq::Error::Timeout(_)) => format!(
                "Nothing more could be sent to {host} for a while, so the sending was given up. \
                 Check the connection and try again."
            ),
            _ => format!(
                "The connection to {host} was lost before the whole file had gone. Try again."
            ),
        }))
    }
}

/// What the two ends of a request share: the file being read ([`Body`]) and the connection it
/// goes into ([`Line`]).
struct Trip {
    sending: Arc<Sending>,
    size: u64,
    /// How much the connection has taken.
    gone: AtomicU64,
    /// The server answered before it had the whole file: the rest is not sent.
    answered: AtomicBool,
    /// A write failed, and why: nothing more can be written, but there may be an answer to read.
    broken: AtomicBool,
    why_broken: Mutex<Option<ureq::Error>>,
    /// What went wrong on this side.
    failure: Mutex<Option<String>>,
    progress: Progress,
    /// When the page was last told.
    told: Mutex<Option<Instant>>,
    look_every: Duration,
}

impl Trip {
    fn fail(&self, message: String) -> io::Error {
        *self.failure.lock().unwrap() = Some(message);
        io::Error::other("not sent")
    }

    /// The next bytes of the file are about to go, the last ones with `whole`. An error when
    /// they must not.
    fn hand_out(&self, whole: bool) -> io::Result<()> {
        let mut state = self.sending.state.lock().unwrap();
        match state.stage {
            Stage::Ready => {
                if let Some(note) = &state.note {
                    note(News::Going).map_err(|message| self.fail(message))?;
                }
                state.stage = Stage::Going;
            }
            Stage::Going => {}
            _ => return Err(io::Error::other("stopped")),
        }
        if whole {
            if let Some(note) = &state.note {
                note(News::Whole).map_err(|message| self.fail(message))?;
            }
            state.stage = Stage::Whole;
        }
        Ok(())
    }

    /// The connection has taken `amount` more bytes of the file.
    fn went(&self, amount: usize) {
        let gone = self.gone.fetch_add(amount as u64, Ordering::AcqRel) + amount as u64;
        let mut told = self.told.lock().unwrap();
        if gone == self.size || told.is_none_or(|at| at.elapsed() >= TELL_EVERY) {
            *told = Some(Instant::now());
            (self.progress)(gone, self.size);
        }
    }
}

/// The file, as the request reads it.
struct Body {
    file: File,
    read: u64,
    trip: Arc<Trip>,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.trip.size - self.read;
        let most = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        if most == 0 {
            return Ok(0);
        }
        if self.trip.answered.load(Ordering::Acquire) {
            // `ureq` reads the answer once it has had the whole body: these bytes are never
            // written (`Line::transmit_output`).
            self.read += most as u64;
            return Ok(most);
        }
        let n = match self.file.read(&mut buf[..most]) {
            Ok(n) if n > 0 => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return self.read(buf),
            // Shorter than it was, or not readable any more.
            _ => return Err(self.trip.fail(NOT_READ.to_owned())),
        };
        self.read += n as u64;
        self.trip.hand_out(self.read == self.trip.size)?;
        Ok(n)
    }
}

/// Puts [`Raw`] under the TLS.
struct Under(Arc<Trip>);

impl std::fmt::Debug for Under {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Under")
    }
}

impl<In: Transport> Connector<In> for Under {
    type Out = Raw;

    fn connect(&self, _: &ConnectionDetails, line: Option<In>) -> Result<Option<Raw>, ureq::Error> {
        Ok(line.map(|line| Raw {
            line: Box::new(line),
            trip: self.0.clone(),
        }))
    }
}

/// The socket (or a proxy's tunnel) that the TLS is spoken over. The TLS reads nothing any more
/// once a write of its own has failed, also when an answer has arrived. So while the file goes,
/// a failed write is not told to it, but to [`Line`].
struct Raw {
    line: Box<dyn Transport>,
    trip: Arc<Trip>,
}

impl std::fmt::Debug for Raw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Raw")
    }
}

impl Transport for Raw {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.line.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        if self.trip.broken.load(Ordering::Acquire) {
            return Ok(());
        }
        let written = self.line.transmit_output(amount, timeout);
        if self.trip.sending.stage() == Stage::Ready {
            return written;
        }
        if let Err(error) = written {
            *self.trip.why_broken.lock().unwrap() = Some(error);
            self.trip.broken.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.line.await_input(timeout)
    }

    fn is_open(&mut self) -> bool {
        self.line.is_open()
    }

    fn is_tls(&self) -> bool {
        self.line.is_tls()
    }
}

/// Puts [`Line`] on top.
struct Watched(Arc<Trip>);

impl std::fmt::Debug for Watched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watched")
    }
}

impl<In: Transport> Connector<In> for Watched {
    type Out = Line;

    fn connect(
        &self,
        details: &ConnectionDetails,
        line: Option<In>,
    ) -> Result<Option<Line>, ureq::Error> {
        // A proxy's own connection is made this way too, under the proxy's address: what
        // passes through that one is not for reading.
        let to_server = details.uri.path() == IMPORT_PATH;
        Ok(line.map(|line| Line {
            line: Box::new(line),
            trip: to_server.then(|| self.0.clone()),
            looked: Instant::now(),
            refused: false,
            offered: 0,
        }))
    }
}

/// The connection to the server (inside its TLS), which notices an answer that comes before
/// the whole file has gone.
struct Line {
    line: Box<dyn Transport>,
    /// `None` for a proxy's.
    trip: Option<Arc<Trip>>,
    looked: Instant,
    /// The answer came instead of "go on", and `ureq` was told.
    refused: bool,
    /// How much of what has arrived `ureq` was given a second look at ([`Line::await_input`]).
    offered: usize,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Line")
    }
}

impl Line {
    /// Whether an answer has begun to arrive, waiting for one at most `wait`; `ureq` then finds
    /// it first. An error when the server has hung up without one.
    fn look(&mut self, wait: Duration) -> Result<bool, ureq::Error> {
        let until = Instant::now() + wait;
        loop {
            self.drop_interim();
            if answer_has_begun(self.line.buffers().input()) {
                return Ok(true);
            }
            let left = until.saturating_duration_since(Instant::now());
            let timeout = NextTimeout {
                after: left.max(LOOK).into(),
                reason: ureq::Timeout::PerRead,
                ..NextTimeout::default()
            };
            match self.line.await_input(timeout) {
                Ok(true) => {}
                Ok(false) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
                Err(ureq::Error::Timeout(_)) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
    }

    /// Takes out what has arrived of interim answers (`100 Continue`, `103 Early Hints`, …),
    /// which are no answer; whether "go on" was among them. `ureq` gets to see none of them: it
    /// takes one that carries headers, as a proxy's do, for something else.
    fn drop_interim(&mut self) -> bool {
        let buffers = self.line.buffers();
        let (length, go_on) = interim(buffers.input());
        if length > 0 {
            buffers.input_consume(length);
        }
        go_on
    }

    /// Whether the request waits for the server's word on whether to send the file.
    fn asks(&self) -> bool {
        let ready = |trip: &Arc<Trip>| trip.sending.stage() == Stage::Ready;
        self.trip.as_ref().is_some_and(ready)
    }

    /// Waits for that word: `Ok(true)` when it is an answer, which `ureq` then finds first. When
    /// it is "go on", or none comes in time, `ureq` hears that the time is over, and sends.
    fn word(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let asked = Instant::now();
        let mut goes_on = None;
        loop {
            if self.drop_interim() && goes_on.is_none() {
                goes_on = Some(Instant::now());
            }
            let arrived = self.line.buffers().input();
            let arrived = answer_has_begun(arrived).then_some(arrived.len());
            // `ureq` looks twice: whether it is "go on", then as at any answer (`await_input`).
            if arrived.is_some() && !self.refused {
                self.refused = true;
                return Ok(true);
            }
            if let Some(arrived) = arrived.filter(|n| *n > self.offered) {
                self.offered = arrived;
                return Ok(true);
            }
            // A refusal may be right behind "go on".
            let (since, wait) = match goes_on {
                Some(since) => (since, FIRST_LOOK.into()),
                None => (asked, timeout.after),
            };
            let left = match wait {
                Wait::Exact(wait) => wait.saturating_sub(since.elapsed()).into(),
                never => never,
            };
            let over = || match goes_on {
                Some(_) => ureq::Error::Timeout(ureq::Timeout::Await100),
                None => ureq::Error::Timeout(timeout.reason),
            };
            if left.is_zero() {
                return Err(over());
            }
            let within = NextTimeout {
                after: left,
                ..timeout
            };
            match self.line.await_input(within) {
                Err(ureq::Error::Timeout(_)) => return Err(over()),
                Ok(true) => {}
                other => return other,
            }
        }
    }

    /// The answer is there: nothing more is written, and `ureq` gets to read it.
    fn answered(&mut self, trip: &Trip) {
        self.offered = 0;
        trip.answered.store(true, Ordering::Release);
    }
}

/// The place of the status in `HTTP/1.1 100 Continue`.
const STATUS: usize = 9;

/// How much of what has arrived is interim answers, those that are there whole; and whether
/// one of them is "go on".
fn interim(arrived: &[u8]) -> (usize, bool) {
    let (mut length, mut go_on) = (0, false);
    loop {
        let rest = &arrived[length..];
        let is_one = rest.starts_with(b"HTTP/1.") && rest.get(STATUS) == Some(&b'1');
        match rest.windows(4).position(|four| four == b"\r\n\r\n") {
            Some(end) if is_one => {
                go_on |= rest[STATUS..].starts_with(b"100");
                length += end + 4;
            }
            _ => return (length, go_on),
        }
    }
}

/// Whether anything else has arrived: the beginning of the answer.
fn answer_has_begun(arrived: &[u8]) -> bool {
    let rest = &arrived[interim(arrived).0..];
    rest.len() > STATUS && !(rest.starts_with(b"HTTP/1.") && rest[STATUS] == b'1')
}

impl Transport for Line {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.line.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let Some(trip) = self.trip.clone() else {
            return self.line.transmit_output(amount, timeout);
        };
        let stage = trip.sending.stage();
        if stage == Stage::Ready {
            // The request's own lines, before the file.
            return self.line.transmit_output(amount, timeout);
        }
        if trip.answered.load(Ordering::Acquire) {
            return Ok(());
        }
        if stage == Stage::Going && self.looked.elapsed() >= trip.look_every {
            let answered = self.look(LOOK)?;
            self.looked = Instant::now();
            if answered {
                self.answered(&trip);
                return Ok(());
            }
        }
        let written = self.line.transmit_output(amount, timeout);
        match trip.why_broken.lock().unwrap().take().map_or(written, Err) {
            Ok(()) => {
                trip.went(amount);
                Ok(())
            }
            Err(error) => {
                let stopped = trip.sending.stage() == Stage::Stopped;
                if !stopped && self.look(LAST_LOOK).unwrap_or(false) {
                    self.answered(&trip);
                    return Ok(());
                }
                Err(error)
            }
        }
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        if self.asks() {
            return self.word(timeout);
        }
        // An answer that `look` found, and one that came instead of "go on", are there already
        // and need not have more after them: `ureq` asks for more input before it reads them.
        // So it looks at what has arrived once more before anything is waited for.
        let arrived = self.line.buffers().input().len();
        let again = arrived > self.offered;
        self.offered = arrived;
        if again {
            return Ok(true);
        }
        let more = self.line.await_input(timeout)?;
        if self.trip.is_some() {
            self.drop_interim();
        }
        Ok(more)
    }

    fn is_open(&mut self) -> bool {
        self.line.is_open()
    }

    fn is_tls(&self) -> bool {
        self.line.is_tls()
    }
}

/// The app's sendings: one at a time, and beside it those whose file has gone whole and whose
/// servers have not answered.
#[derive(Default, Clone)]
pub struct Sender(Arc<Mutex<Sendings>>);

#[derive(Default)]
struct Sendings {
    /// Those whose request has not ended, with the origin of their server.
    on: Vec<(String, Arc<Sending>)>,
    /// The last few that are over, by the page's names for them, and whether each was stopped
    /// in time. One that the page stopped before the app had heard of it is here too: its two
    /// calls may arrive in either order.
    over: VecDeque<(String, bool)>,
}

impl Sendings {
    fn is_over(&mut self, id: &str, stopped: bool) {
        self.over.truncate(REMEMBERED - 1);
        self.over.push_front((id.to_owned(), stopped));
    }
}

/// How many of those that are over are remembered.
const REMEMBERED: usize = 16;

/// The place of a sending that is on; free again when this is dropped.
pub struct Slot {
    sender: Sender,
    sending: Arc<Sending>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut all = self.sender.0.lock().unwrap();
        all.on.retain(|(_, on)| !Arc::ptr_eq(on, &self.sending));
        let stopped = self.sending.stage() == Stage::Stopped;
        all.is_over(&self.sending.id, stopped);
    }
}

impl Sender {
    /// Takes the place for `sending`, to the server at `to`. One that was stopped is out of the
    /// way, even when its request has not quite ended, and one whose file has gone whole stands
    /// only in the way of the same server, until that has answered or the move is cancelled
    /// ([`Sender::forget`]).
    pub fn begin(&self, to: &str, sending: &Arc<Sending>) -> Result<Slot, NoAnswer> {
        let mut all = self.0.lock().unwrap();
        if all.over.contains(&(sending.id.clone(), true)) {
            return Err(NoAnswer::stopped());
        }
        let refusal = all.on.iter().find_map(|(server, on)| match on.stage() {
            Stage::Ready | Stage::Going => {
                Some(NoAnswer::not_sent("The file is being sent already."))
            }
            // A page that went away and came back: the server may have the Workspace.
            Stage::Whole if server == to => Some(NoAnswer {
                message: format!(
                    "The file was sent to {} already, and its answer has not come yet.",
                    host_name(to)
                ),
                sent: true,
            }),
            _ => None,
        });
        if let Some(refusal) = refusal {
            all.is_over(&sending.id, false);
            return Err(refusal);
        }
        all.on.push((to.to_owned(), sending.clone()));
        Ok(Slot {
            sender: self.clone(),
            sending: sending.clone(),
        })
    }

    /// Stops the sending `id`, or all there are. Whether it was in time ([`Sending::stop`]);
    /// for one that is over, whether it had been.
    pub fn stop(&self, id: Option<&str>) -> bool {
        let mut all = self.0.lock().unwrap();
        let Some(id) = id else {
            let stopped = all.on.iter().filter(|(_, on)| on.stop());
            return stopped.count() > 0;
        };
        if let Some((_, on)) = all.on.iter().find(|(_, on)| on.id == id) {
            return on.stop();
        }
        if let Some((_, stopped)) = all.over.iter().find(|(over, _)| over == id) {
            return *stopped;
        }
        all.is_over(id, true);
        true
    }

    /// The move to the server at `to` is cancelled, or finished without its answer: that is not
    /// waited for any more ([`Sending::forget`]).
    pub fn forget(&self, to: &str) {
        let all = self.0.lock().unwrap();
        for (_, on) in all.on.iter().filter(|(server, _)| server == to) {
            on.forget();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::News::*;
    use super::*;
    use std::io::{Seek as _, SeekFrom, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Instant;

    /// As a server makes them: 32 bytes as base64url.
    pub const TICKET: &str = "q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80";
    const MB: u64 = 1024 * 1024;
    /// Two servers, for what does not ask any.
    const A: &str = "https://a.example.org";
    const B: &str = "https://b.example.org";
    /// More than the page can carry.
    const BIG: u64 = crate::transfer::MAX_MOVE_BYTES + 88 * MB;

    pub const LIMITS: Limits = Limits {
        connect: Duration::from_secs(5),
        go_ahead: Duration::from_secs(5),
        idle: Duration::from_secs(20),
        answer: Duration::from_secs(20),
        look_every: Duration::from_millis(20),
    };

    /// The one connection a test's server takes, its request read up to the file.
    pub struct Conn {
        stream: TcpStream,
        head: String,
    }

    impl Conn {
        fn header(&self, name: &str) -> Option<&str> {
            self.head.lines().skip(1).find_map(|line| {
                let (n, v) = line.split_once(": ")?;
                n.eq_ignore_ascii_case(name).then_some(v)
            })
        }

        pub fn write(&mut self, text: &str) {
            self.stream.write_all(text.as_bytes()).unwrap();
        }

        /// Asks for the file (`Expect: 100-continue`).
        pub fn go_on(&mut self) {
            self.write("HTTP/1.1 100 Continue\r\n\r\n");
        }

        /// Reads the file up to `most` bytes, or until the app hangs up: how many came, and
        /// the last few.
        pub fn take(&mut self, most: u64) -> (u64, Vec<u8>) {
            let mut buf = vec![0u8; 256 * 1024];
            let (mut got, mut last) = (0u64, Vec::new());
            while got < most {
                let want = buf.len().min((most - got) as usize);
                match self.stream.read(&mut buf[..want]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        got += n as u64;
                        last.extend_from_slice(&buf[n.saturating_sub(5)..n]);
                        last.drain(..last.len().saturating_sub(5));
                    }
                }
            }
            (got, last)
        }

        pub fn answer(&mut self, status: &str, body: &str) {
            let length = body.len();
            self.write(&format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                 Content-Length: {length}\r\n\r\n{body}"
            ));
        }
    }

    /// A server for one connection, and what `handle` made of it.
    pub fn serve<T: Send + 'static>(
        handle: impl FnOnce(Conn) -> T + Send + 'static,
    ) -> (String, JoinHandle<T>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = origin_of(&listener);
        let served = std::thread::spawn(move || handle(accept(&listener)));
        (origin, served)
    }

    /// A server for as many connections as there are `handles`, one after the other.
    pub fn serve_each(handles: Vec<Box<dyn FnOnce(Conn) + Send>>) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = origin_of(&listener);
        let served = std::thread::spawn(move || {
            for handle in handles {
                handle(accept(&listener));
            }
        });
        (origin, served)
    }

    fn origin_of(listener: &TcpListener) -> String {
        format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
    }

    fn accept(listener: &TcpListener) -> Conn {
        let (mut stream, _) = listener.accept().unwrap();
        let (mut head, mut byte) = (Vec::new(), [0u8]);
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        Conn { stream, head }
    }

    /// A file of `size` bytes, nearly all of them a hole. Windows writes the hole out, which
    /// takes seconds for a large one: a test that measures time makes it before its clock starts.
    fn file_of(size: u64) -> File {
        let mut file = tempfile::tempfile().unwrap();
        file.set_len(size).unwrap();
        file.write_all(&b"first"[..size.min(5) as usize]).unwrap();
        if size > 10 {
            file.seek(SeekFrom::End(-5)).unwrap();
            file.write_all(b"last!").unwrap();
        }
        file.rewind().unwrap();
        file
    }

    /// One sending, and what the app was told of it.
    struct Test {
        sending: Arc<Sending>,
        notes: Arc<Mutex<Vec<News>>>,
        progress: Arc<Mutex<Vec<(u64, u64)>>>,
        limits: Limits,
    }

    impl Test {
        fn new() -> Test {
            Test {
                sending: Sending::new("1".to_owned()),
                notes: Arc::default(),
                progress: Arc::default(),
                limits: LIMITS,
            }
        }

        fn parcel(&self, origin: &str, size: u64) -> Parcel {
            let (notes, progress) = (self.notes.clone(), self.progress.clone());
            Parcel {
                file: file_of(size),
                size,
                origin: origin.to_owned(),
                ticket: Secret::new(TICKET),
                note: Box::new(move |news| {
                    notes.lock().unwrap().push(news);
                    Ok(())
                }),
                progress: Box::new(move |sent, of| progress.lock().unwrap().push((sent, of))),
            }
        }

        fn send(&self, origin: &str, size: u64) -> Result<Answer, NoAnswer> {
            self.sending.send(self.parcel(origin, size), &self.limits)
        }

        /// What was noted of the move, in order.
        fn notes(&self) -> Vec<News> {
            self.notes.lock().unwrap().clone()
        }

        fn progress(&self) -> Vec<(u64, u64)> {
            self.progress.lock().unwrap().clone()
        }

        /// Waits until some of the file has gone.
        fn under_way(&self) {
            let until = Instant::now() + Duration::from_secs(10);
            while self.progress().is_empty() {
                assert!(Instant::now() < until, "nothing was sent");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn error(answer: Result<Answer, NoAnswer>) -> NoAnswer {
        let error = answer.expect_err("no answer");
        assert!(!error.message.contains(TICKET), "{}", error.message);
        assert!(!format!("{error:?}").contains(TICKET));
        assert!(error.message.ends_with('.'), "{}", error.message);
        error
    }

    #[test]
    fn a_large_file_goes_from_disk_and_the_answer_comes_back() {
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            let got = conn.take(BIG);
            conn.answer("200 OK", r#"{"members":[],"you_were":"Ada"}"#);
            (conn.head, got)
        });
        let test = Test::new();
        let started = Instant::now();
        let answer = test.send(&origin, BIG).unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body["you_were"], "Ada");
        let (head, (got, last)) = server.join().unwrap();
        assert_eq!((got, &last[..]), (BIG, &b"last!"[..]));

        // As the server's contract says (api.md §19).
        let mut lines = head.lines();
        assert_eq!(
            lines.next(),
            Some("POST /api/workspace/import HTTP/1.1"),
            "{head}"
        );
        let conn = |name: &str| {
            let mut found = head.lines().filter_map(|line| line.split_once(": "));
            found
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.to_owned())
        };
        assert_eq!(conn("X-Infall-Import-Ticket").as_deref(), Some(TICKET));
        // That one is a proxy's to use, and the session stays in the page.
        assert_eq!(conn("Authorization"), None);
        assert_eq!(conn("Origin"), Some(origin));
        assert_eq!(conn("X-Infall-Request").as_deref(), Some("1"));
        assert_eq!(conn("Content-Length"), Some(BIG.to_string()));
        assert_eq!(
            conn("Content-Type").as_deref(),
            Some("application/octet-stream")
        );
        assert_eq!(conn("Cookie"), None);

        // The server said that it has it.
        assert_eq!(test.notes(), [Going, Whole, Arrived]);
        // Told of its progress a few times a second, and at the end.
        let told = test.progress();
        assert!(told.is_sorted(), "{told:?}");
        assert!(told.iter().all(|(sent, of)| sent <= of && *of == BIG));
        assert_eq!(told.last(), Some(&(BIG, BIG)));
        let calm = started.elapsed().as_millis() / 200 + 3;
        assert!(told.len() as u128 <= calm, "{} times", told.len());
    }

    #[test]
    fn a_refusal_before_the_file_is_asked_for_sends_nothing_of_it() {
        for (status, code) in [
            ("401 Unauthorized", "not_signed_in"),
            ("409 Conflict", "not_empty"),
            ("413 Payload Too Large", "too_large"),
        ] {
            let body = format!(r#"{{"error":{{"code":"{code}","message":"No."}}}}"#);
            let (origin, server) = serve(move |mut conn| {
                let expects = conn.header("Expect").map(str::to_owned);
                conn.answer(status, &body);
                (expects, conn.take(u64::MAX).0)
            });
            let test = Test::new();
            let answer = test.send(&origin, 50 * MB).unwrap();
            assert_eq!(answer.status.to_string(), status[..3]);
            assert_eq!(answer.body["error"]["code"], code);
            let (expects, got) = server.join().unwrap();
            assert_eq!((expects.as_deref(), got), (Some("100-continue"), 0));
            // It never counted as sent; that the server has a Workspace may matter for an
            // earlier sending.
            let not_empty = code == "not_empty";
            assert_eq!(test.notes(), [NotEmpty][usize::from(!not_empty)..]);
            assert!(test.progress().is_empty());
        }
    }

    #[test]
    fn a_refusal_while_the_file_is_going_is_told_and_the_rest_stays_here() {
        /// What a server does after its early answer.
        #[derive(Clone, Copy, Debug)]
        enum Then {
            /// Closes with bytes of the file unread: the app's side is told by a reset. Not on
            /// Windows, where a reset throws away what has arrived: there the answer is had
            /// only when the app reads it first.
            HangsUp,
            /// Closes its own side and reads what still comes, as servers do that want their
            /// answer read ("lingering close").
            Lingers,
            ReadsOn,
            ReadsNothing,
        }
        for (then, asked) in [
            (Then::HangsUp, true),
            (Then::Lingers, true),
            (Then::ReadsOn, true),
            (Then::ReadsNothing, true),
            // One that does not know `Expect`: the app does not wait for it for ever.
            (Then::Lingers, false),
        ] {
            if cfg!(windows) && matches!(then, Then::HangsUp) {
                continue;
            }
            let (done, over) = mpsc::channel::<()>();
            let (origin, server) = serve(move |mut conn| {
                if asked {
                    conn.go_on();
                }
                let (first, _) = conn.take(3 * MB);
                if matches!(then, Then::ReadsNothing) {
                    // The app is stuck in a write by now.
                    std::thread::sleep(Duration::from_millis(200));
                }
                conn.answer("413 Payload Too Large", r#"{"error":{"code":"too_large"}}"#);
                match then {
                    Then::HangsUp => {
                        // As a server's own "lingering close": the answer has time to arrive.
                        std::thread::sleep(Duration::from_millis(100));
                        first
                    }
                    Then::Lingers => {
                        conn.stream.shutdown(std::net::Shutdown::Write).unwrap();
                        first + conn.take(u64::MAX).0
                    }
                    Then::ReadsOn => first + conn.take(u64::MAX).0,
                    Then::ReadsNothing => {
                        over.recv().unwrap();
                        first
                    }
                }
            });
            let mut test = Test::new();
            test.limits.idle = Duration::from_millis(500);
            if !asked {
                test.limits.go_ahead = Duration::from_millis(50);
            }
            let parcel = test.parcel(&origin, BIG);
            let started = Instant::now();
            let answer = test.sending.send(parcel, &test.limits);
            assert!(started.elapsed() < Duration::from_secs(10), "{then:?}");
            let answer = answer.unwrap_or_else(|e| panic!("{then:?}: {e:?}"));
            assert_eq!(answer.status, 413, "{then:?}");
            assert_eq!(answer.body["error"]["code"], "too_large", "{then:?}");
            let _ = done.send(());
            assert!(server.join().unwrap() < BIG, "{then:?}");
            // It cannot have the Workspace: it never had the whole file.
            assert_eq!(test.notes(), [Going, NotThere], "{then:?}");
            assert!(test.progress().iter().all(|(sent, _)| *sent < BIG));
        }
    }

    #[test]
    fn stopping_half_way_ends_the_request() {
        // Also when the server reads nothing, and the app is stuck in a write.
        for reads in [true, false] {
            let (origin, server) = serve(move |mut conn| {
                conn.go_on();
                let mut got = 0;
                if !reads {
                    std::thread::sleep(Duration::from_millis(300));
                }
                loop {
                    let (more, _) = conn.take(MB);
                    got += more;
                    if more < MB {
                        return got;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            let test = Test::new();
            let parcel = test.parcel(&origin, BIG);
            let sent = std::thread::scope(|scope| {
                let going = scope.spawn(|| test.sending.send(parcel, &test.limits));
                test.under_way();
                std::thread::sleep(Duration::from_millis(50));
                let stopped = Instant::now();
                assert!(test.sending.stop());
                // At once an ordinary waiting move again, before the request has ended.
                assert_eq!(test.notes(), [Going, NotThere]);
                let sent = going.join().unwrap();
                assert!(stopped.elapsed() < Duration::from_secs(2));
                sent
            });
            let error = error(sent);
            assert!(!error.sent);
            assert!(error.message.contains("stopped"), "{}", error.message);
            assert!(server.join().unwrap() < BIG);
            assert_eq!(test.notes(), [Going, NotThere], "said once");
            // Stopped is stopped.
            assert!(test.sending.stop());
        }
    }

    #[test]
    fn a_sending_stopped_before_it_began_sends_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let test = Test::new();
        assert!(test.sending.stop());
        let error = error(test.send(&origin, MB));
        assert!(!error.sent && error.message.contains("stopped"));
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err(), "nobody was asked");
        assert_eq!((test.notes(), test.progress()), (vec![], vec![]));
    }

    #[test]
    fn nothing_stops_it_once_the_whole_file_has_gone() {
        let (got_it, whole) = mpsc::channel();
        let (go, answer) = mpsc::channel::<()>();
        let (origin, server) = serve(move |mut conn| {
            conn.go_on();
            got_it.send(conn.take(MB).0).unwrap();
            answer.recv().unwrap();
            conn.answer("200 OK", r#"{"members":[]}"#);
        });
        let test = Test::new();
        let sent = std::thread::scope(|scope| {
            let going = scope.spawn(|| test.send(&origin, MB));
            assert_eq!(whole.recv().unwrap(), MB);
            assert!(!test.sending.stop());
            go.send(()).unwrap();
            going.join().unwrap()
        });
        assert_eq!(sent.unwrap().status, 200);
        assert_eq!(test.notes(), [Going, Whole, Arrived]);
        server.join().unwrap();
        // Nor once it is over.
        assert!(!test.sending.stop());
        assert_eq!(test.notes(), [Going, Whole, Arrived]);
    }

    #[test]
    fn a_server_that_ends_after_the_whole_file_leaves_it_unknown() {
        for says in ["", "HTTP/1.1 200 OK\r\nContent-Le"] {
            let (origin, server) = serve(move |mut conn| {
                conn.go_on();
                let got = conn.take(5 * MB).0;
                conn.write(says);
                got
            });
            let test = Test::new();
            let error = error(test.send(&origin, 5 * MB));
            assert_eq!(server.join().unwrap(), 5 * MB);
            assert!(error.sent, "{}", error.message);
            assert!(error.message.contains("127.0.0.1"), "{}", error.message);
            assert_eq!(test.notes(), [Going, Whole], "it may have arrived");
            assert_eq!(test.progress().last(), Some(&(5 * MB, 5 * MB)));
        }
    }

    #[test]
    fn a_connection_lost_half_way_is_said_and_the_move_is_not_sent() {
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            conn.take(2 * MB).0
        });
        let test = Test::new();
        let error = error(test.send(&origin, BIG));
        server.join().unwrap();
        assert!(!error.sent);
        assert!(error.message.contains("127.0.0.1"), "{}", error.message);
        assert_eq!(test.notes(), [Going, NotThere]);
    }

    #[test]
    fn nobody_there_is_said_before_anything_counts_as_sent() {
        let port = {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().port()
        };
        let test = Test::new();
        let error = error(test.send(&format!("http://127.0.0.1:{port}"), MB));
        assert!(!error.sent);
        assert_eq!((test.notes(), test.progress()), (vec![], vec![]));
    }

    #[test]
    fn a_redirect_is_not_followed() {
        for status in [
            "302 Found",
            "307 Temporary Redirect",
            "308 Permanent Redirect",
        ] {
            // Before the file is asked for, and after it was taken whole.
            for takes in [false, true] {
                let other = TcpListener::bind("127.0.0.1:0").unwrap();
                let to = format!("http://127.0.0.1:{}", other.local_addr().unwrap().port());
                let (origin, server) = serve(move |mut conn| {
                    if takes {
                        conn.go_on();
                        conn.take(MB);
                    }
                    conn.write(&format!(
                        "HTTP/1.1 {status}\r\nLocation: {to}/api/workspace/import\r\n\
                         Content-Length: 0\r\n\r\n"
                    ));
                });
                let test = Test::new();
                let answer = test.send(&origin, MB).unwrap();
                server.join().unwrap();
                assert_eq!(answer.status.to_string(), status[..3]);
                assert_eq!(answer.body, Value::Null);
                other.set_nonblocking(true).unwrap();
                assert!(other.accept().is_err(), "the other server was asked");
            }
        }
    }

    #[test]
    fn a_slow_answer_is_waited_for_longer_than_a_stuck_line() {
        let slow = |wait: u64| {
            serve(move |mut conn| {
                conn.go_on();
                conn.take(MB);
                std::thread::sleep(Duration::from_millis(wait));
                let _ = conn
                    .stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
            })
        };
        let mut test = Test::new();
        test.limits.idle = Duration::from_millis(100);
        let (origin, server) = slow(800);
        assert_eq!(test.send(&origin, MB).unwrap().status, 200);
        server.join().unwrap();
        // Not for ever either.
        let mut test = Test::new();
        test.limits.answer = Duration::from_millis(100);
        let (origin, server) = slow(800);
        let error = error(test.send(&origin, MB));
        assert!(error.sent);
        assert_eq!(test.notes(), [Going, Whole]);
        server.join().unwrap();
    }

    #[test]
    fn a_line_on_which_nothing_moves_is_given_up() {
        let (done, over) = mpsc::channel::<()>();
        let (origin, server) = serve(move |mut conn| {
            conn.go_on();
            over.recv().unwrap();
        });
        let mut test = Test::new();
        test.limits.idle = Duration::from_millis(300);
        let parcel = test.parcel(&origin, BIG);
        let started = Instant::now();
        let error = error(test.sending.send(parcel, &test.limits));
        assert!(started.elapsed() < Duration::from_secs(10));
        done.send(()).unwrap();
        server.join().unwrap();
        assert!(!error.sent);
        assert_eq!(test.notes(), [Going, NotThere]);
    }

    #[test]
    fn a_move_that_cannot_be_noted_as_sent_is_not_sent() {
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            conn.take(u64::MAX).0
        });
        let test = Test::new();
        let mut parcel = test.parcel(&origin, 5 * MB);
        parcel.note = Box::new(|_| Err("The list could not be saved.".to_owned()));
        let error = error(test.sending.send(parcel, &test.limits));
        assert_eq!(error.message, "The list could not be saved.");
        assert!(!error.sent);
        assert_eq!(server.join().unwrap(), 0);
    }

    #[test]
    fn a_file_that_ends_too_early_is_never_sent_whole() {
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            conn.take(u64::MAX).0
        });
        let test = Test::new();
        let mut parcel = test.parcel(&origin, 5 * MB);
        parcel.size += 1;
        let error = error(test.sending.send(parcel, &test.limits));
        assert_eq!(error.message, NOT_READ);
        assert!(!error.sent);
        assert_eq!(server.join().unwrap(), 5 * MB);
        assert_eq!(test.notes(), [Going, NotThere]);
    }

    #[test]
    fn an_answer_is_bounded_and_need_not_have_a_body_that_can_be_read() {
        let json = |inside: usize| format!("\"{}\"", "x".repeat(inside));
        for (length, body, read) in [
            (None, r#"{"a":1}"#.to_owned(), serde_json::json!({"a":1})),
            (None, "<h1>Bad gateway</h1>".to_owned(), Value::Null),
            (None, String::new(), Value::Null),
            // Cut short: a success that cannot be read, which the page asks the server about.
            (Some(500), r#"{"a":1}"#.to_owned(), Value::Null),
            (None, json(MAX_ANSWER_BYTES as usize + 1), Value::Null),
            (None, json(1000), Value::String("x".repeat(1000))),
        ] {
            let (origin, server) = serve(move |mut conn| {
                conn.go_on();
                conn.take(MB);
                let length = length.unwrap_or(body.len());
                conn.write(&format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n"
                ));
                // The app may hang up in the middle of what is too long.
                let _ = conn.stream.write_all(body.as_bytes());
            });
            let answer = Test::new().send(&origin, MB).unwrap();
            assert_eq!((answer.status, answer.body), (200, read));
            server.join().unwrap();
        }
    }

    #[test]
    fn a_ticket_goes_out_once_whatever_comes_back() {
        // The server takes a ticket once, so a second request with it could only be refused,
        // and would hide what became of the first.
        for says in [
            // Nothing at all, before the file and in the middle of it.
            "",
            "HTTP/1.1 100 Continue\r\n\r\n",
            "HTTP/1.1 417 Expectation Failed\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 0\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: /api/workspace/import\r\n\
             Content-Length: 0\r\n\r\n",
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let server = std::thread::spawn(move || {
                for (requests, stream) in listener.incoming().enumerate() {
                    let mut stream = stream.unwrap();
                    let mut head = [0u8; 4096];
                    let n = stream.read(&mut head).unwrap();
                    if head[..n].starts_with(b"GET /done") {
                        return requests;
                    }
                    stream.write_all(says.as_bytes()).unwrap();
                }
                unreachable!()
            });
            let _ = Test::new().send(&origin, 5 * MB);
            let mut done = TcpStream::connect(origin.strip_prefix("http://").unwrap()).unwrap();
            done.write_all(b"GET /done HTTP/1.1\r\n\r\n").unwrap();
            assert_eq!(server.join().unwrap(), 1, "{says:?}");
        }
    }

    #[test]
    fn every_interim_answer_is_taken_for_what_it_is() {
        const GO_ON: &str = "HTTP/1.1 100 Continue\r\n\r\n";
        // A proxy's, with its headers.
        const WITH_HEADERS: &str = "HTTP/1.1 100 Continue\r\nServer: x\r\nVia: 1.1 y\r\n\r\n";
        const HINTS: &str = "HTTP/1.1 103 Early Hints\r\nLink: </x>\r\n\r\n";
        const WORKING: &str = "HTTP/1.1 102 Processing\r\n\r\n";
        let long = Duration::from_secs(5);
        for (first, go_ahead) in [
            (vec![GO_ON], long),
            (vec![WITH_HEADERS], long),
            (vec![WITH_HEADERS, GO_ON], long),
            (vec![HINTS, GO_ON], long),
            (vec![HINTS, WITH_HEADERS], long),
            (vec![WORKING, WORKING, GO_ON], long),
            // In pieces.
            (
                vec!["HTTP/1.1 100 Con", "tinue\r\nServer: x\r\n", "\r\n"],
                long,
            ),
            (
                vec![
                    "HTTP/1.1 103 Early Hints\r\n",
                    "\r\nHTTP/1.",
                    "1 100 x\r\n\r\n",
                ],
                long,
            ),
            // None of these is the server's word on the file: it goes when that does not come.
            (vec![HINTS], Duration::from_millis(200)),
            (vec![WORKING, HINTS], Duration::from_millis(200)),
        ] {
            let said = first.concat();
            let (origin, server) = serve(move |mut conn| {
                for piece in first {
                    conn.write(piece);
                    std::thread::sleep(Duration::from_millis(20));
                }
                let got = conn.take(MB).0;
                let _ = conn
                    .stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
                got
            });
            let mut test = Test::new();
            test.limits.go_ahead = go_ahead;
            test.limits.answer = Duration::from_secs(3);
            let started = Instant::now();
            let answer = test.send(&origin, MB);
            let took = started.elapsed();
            let answer = answer.unwrap_or_else(|e| panic!("{said:?}: {e:?}"));
            assert_eq!(server.join().unwrap(), MB, "{said:?}");
            assert_eq!(answer.status, 200, "{said:?}");
            assert!(took < Duration::from_secs(2), "{said:?}: {took:?}");
        }
        // A refusal after them is one.
        for first in [HINTS, WORKING, WITH_HEADERS] {
            let (origin, server) = serve(move |mut conn| {
                conn.write(first);
                std::thread::sleep(Duration::from_millis(20));
                conn.answer("409 Conflict", r#"{"error":{"code":"not_empty"}}"#);
                conn.take(u64::MAX).0
            });
            let test = Test::new();
            let answer = test
                .send(&origin, MB)
                .unwrap_or_else(|e| panic!("{first:?}: {e:?}"));
            assert_eq!(
                (answer.status, server.join().unwrap()),
                (409, 0),
                "{first:?}"
            );
        }
    }

    #[test]
    fn a_refusal_right_behind_the_go_ahead_comes_before_the_file() {
        // A proxy (Caddy) says "go on" for a server behind it that has not looked yet.
        let (origin, server) = serve(|mut conn| {
            conn.write("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 100 Continue\r\nServer: x\r\n\r\n");
            std::thread::sleep(Duration::from_millis(30));
            conn.answer("409 Conflict", r#"{"error":{"code":"not_empty"}}"#);
            conn.take(u64::MAX).0
        });
        let test = Test::new();
        let answer = test.send(&origin, BIG).unwrap();
        assert_eq!(answer.status, 409);
        assert_eq!(answer.body["error"]["code"], "not_empty");
        assert_eq!(server.join().unwrap(), 0);
        assert_eq!(test.notes(), [NotEmpty], "it never counted as sent");
    }

    #[test]
    fn a_second_go_ahead_is_not_the_answer() {
        // The proxy's own, and the one of the server behind it, with the proxy's headers.
        const FIRST: &str = "HTTP/1.1 100 Continue\r\n\r\n";
        const SECOND: &str = "HTTP/1.1 100 Continue\r\nServer: x\r\n\r\n";
        for size in [1, MB, 50 * MB] {
            // At once, a moment later, while the file goes, and when it has gone.
            for second in 0..4 {
                let (origin, server) = serve(move |mut conn| {
                    conn.write(FIRST);
                    match second {
                        0 => conn.write(SECOND),
                        1 => {
                            std::thread::sleep(Duration::from_millis(20));
                            conn.write(SECOND);
                        }
                        2 => {
                            conn.take(size / 2);
                            conn.write(SECOND);
                        }
                        _ => {}
                    }
                    let rest = if second == 2 { size - size / 2 } else { size };
                    assert_eq!(conn.take(rest).0, rest);
                    if second == 3 {
                        conn.write(SECOND);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                    conn.answer("200 OK", "{}");
                });
                let answer = Test::new().send(&origin, size);
                server.join().unwrap();
                let answer = answer.unwrap_or_else(|e| panic!("{size} {second}: {e:?}"));
                assert_eq!(answer.status, 200, "{size} {second}");
            }
        }
    }

    /// Stands in for the encryption, with what matters of it here (rustls does so): a write
    /// that fails is said only by the next call, and as it is still to be written, by every
    /// call after that. So nothing is read any more.
    #[derive(Debug)]
    struct LikeTls;

    #[derive(Debug)]
    struct Sealed<T> {
        line: T,
        failed: bool,
    }

    impl<T> Sealed<T> {
        fn left_over(&self) -> Result<(), ureq::Error> {
            match self.failed {
                true => Err(io::Error::from(io::ErrorKind::BrokenPipe).into()),
                false => Ok(()),
            }
        }
    }

    impl<T: Transport> Connector<T> for LikeTls {
        type Out = Sealed<T>;

        fn connect(
            &self,
            _: &ConnectionDetails,
            line: Option<T>,
        ) -> Result<Option<Sealed<T>>, ureq::Error> {
            let failed = false;
            Ok(line.map(|line| Sealed { line, failed }))
        }
    }

    impl<T: Transport> Transport for Sealed<T> {
        fn buffers(&mut self) -> &mut dyn Buffers {
            self.line.buffers()
        }

        fn transmit_output(&mut self, n: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
            self.left_over()?;
            self.failed = self.line.transmit_output(n, timeout).is_err();
            Ok(())
        }

        fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
            self.left_over()?;
            self.line.await_input(timeout)
        }

        fn is_open(&mut self) -> bool {
            self.line.is_open()
        }
    }

    #[test]
    fn a_refusal_is_read_although_the_write_after_it_failed() {
        let mut test = Test::new();
        // No look on the way: only the failed write leads to the answer. It fails because
        // nothing more goes: a reset would throw the answer away on Windows.
        test.limits.look_every = Duration::from_secs(60);
        test.limits.idle = Duration::from_millis(300);
        let (done, over) = mpsc::channel::<()>();
        let (origin, server) = serve(move |mut conn| {
            conn.go_on();
            conn.take(3 * MB);
            conn.answer("413 Payload Too Large", r#"{"error":{"code":"too_large"}}"#);
            over.recv().unwrap();
        });
        let parcel = test.parcel(&origin, BIG);
        let answer = test.sending.send_over(parcel, &test.limits, LikeTls);
        done.send(()).unwrap();
        server.join().unwrap();
        let answer = answer.unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(answer.status, 413);
        assert_eq!(answer.body["error"]["code"], "too_large");
        assert_eq!(test.notes(), [Going, NotThere]);
    }

    #[test]
    fn a_line_lost_under_the_encryption_is_not_taken_for_the_whole_file() {
        let mut test = Test::new();
        test.limits.look_every = Duration::from_secs(60);
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            conn.take(BIG - 40 * MB);
        });
        let parcel = test.parcel(&origin, BIG);
        let sent = test.sending.send_over(parcel, &test.limits, LikeTls);
        server.join().unwrap();
        assert!(!error(sent).sent);
        assert_eq!(test.notes(), [Going, NotThere]);
        assert!(test.progress().iter().all(|(sent, _)| *sent < BIG));
    }

    #[test]
    fn only_the_servers_own_words_say_what_became_of_a_whole_file() {
        const BROUGHT_IN: &str = r#"{"members":[],"you_were":"Ada"}"#;
        let refusal = |code: &str| format!(r#"{{"error":{{"code":"{code}","message":"No."}}}}"#);
        for (status, body, said) in [
            ("200 OK", BROUGHT_IN.to_owned(), Some(Arrived)),
            // Somebody else's page, or a success that cannot be read: the page asks the server.
            ("200 OK", "<h1>Sign in</h1>".to_owned(), None),
            ("200 OK", "{}".to_owned(), None),
            (
                "400 Bad Request",
                refusal("not_a_workspace_file"),
                Some(NotThere),
            ),
            ("401 Unauthorized", refusal("not_signed_in"), Some(NotThere)),
            (
                "422 Unprocessable Entity",
                refusal("newer_version"),
                Some(NotThere),
            ),
            // It may have failed after it had brought the file in.
            ("500 Internal Server Error", refusal("internal"), None),
            ("503 Service Unavailable", refusal("busy"), None),
            // Not even when it says why.
            ("500 Internal Server Error", refusal("not_empty"), None),
            ("409 Conflict", refusal("not_empty"), Some(NotEmpty)),
            // A proxy that did not wait for the server's answer, or had none.
            ("502 Bad Gateway", "<h1>502</h1>".to_owned(), None),
            ("504 Gateway Timeout", String::new(), None),
            ("524 A Timeout Occurred", "error code: 524".to_owned(), None),
            ("408 Request Timeout", String::new(), None),
            ("302 Found", String::new(), None),
        ] {
            let (origin, server) = serve(move |mut conn| {
                conn.go_on();
                conn.take(MB);
                conn.answer(status, &body);
            });
            let test = Test::new();
            let answer = test.send(&origin, MB).unwrap();
            server.join().unwrap();
            assert_eq!(answer.status.to_string(), status[..3]);
            let expected: Vec<_> = [Going, Whole].into_iter().chain(said).collect();
            assert_eq!(test.notes(), expected, "{status}");
        }
    }

    #[test]
    fn a_whole_file_that_cannot_be_noted_does_not_go_whole() {
        let (origin, server) = serve(|mut conn| {
            conn.go_on();
            conn.take(u64::MAX).0
        });
        let test = Test::new();
        let mut parcel = test.parcel(&origin, 5 * MB);
        let notes = test.notes.clone();
        parcel.note = Box::new(move |news| {
            notes.lock().unwrap().push(news);
            match news {
                Whole => Err("The list could not be saved.".to_owned()),
                _ => Ok(()),
            }
        });
        let sent = test.sending.send(parcel, &test.limits);
        let got = server.join().unwrap();
        let error = error(sent);
        assert_eq!(error.message, "The list could not be saved.");
        assert!(!error.sent);
        assert!(got < 5 * MB);
        assert_eq!(test.notes(), [Going, Whole, NotThere]);
    }

    /// The server crate itself, on both sides of the contract: a Local Workspace's file, a
    /// Team server, a ticket its Admin's page got.
    #[test]
    fn a_team_server_takes_the_file_with_the_ticket_it_gave() {
        use infall_server::local::{LocalOptions, Preset, export_for_move, start_local};
        use infall_server::{Clock, build_app_with, config::Config, create_admin, serve_until};

        const PASSWORD: &str = "a long enough password";
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        std::fs::create_dir(&web).unwrap();
        std::fs::write(web.join("index.html"), "<!doctype html>").unwrap();
        let db = dir.path().join("local.sqlite");
        let options = LocalOptions {
            db: db.clone(),
            web_dir: web.clone(),
            preset: Preset::Tutorial,
            member_name: "Ada".to_owned(),
            port: None,
            read_only: false,
            moved_to: None,
        };
        let path = dir.path().join("move.infall");
        tauri::async_runtime::block_on(async {
            start_local(options).await.unwrap().stop().await;
        });
        export_for_move(&db, &path).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        listener.set_nonblocking(true).unwrap();
        let store = infall_server::store::SqliteStore::open(&dir.path().join("team.db"));
        let store: Arc<dyn infall_server::store::Store> = Arc::new(store.unwrap());
        let mut config = Config::for_tests(&web);
        config.db = dir.path().join("team.db");
        config.public_origin = origin.clone();
        create_admin(&*store, "bo@example.org", "Bo", PASSWORD, 1).unwrap();
        tauri::async_runtime::spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let (app, shutdown) = build_app_with(config, store, Clock::System).unwrap();
            let never = std::future::pending();
            serve_until(listener, app, shutdown, never, Duration::ZERO).await
        });

        // As the page does it, with the Admin's session.
        let page: ureq::Agent = address::client().build().into();
        let write = |path: &str, cookie: &str, body: &str| {
            page.post(format!("{origin}{path}"))
                .header("Origin", &origin)
                .header("X-Infall-Request", "1")
                .header("Content-Type", "application/json")
                .header("Cookie", cookie)
                .send(body)
                .unwrap()
        };
        let signed_in = write(
            "/api/auth/login",
            "",
            &format!(r#"{{"email":"bo@example.org","password":"{PASSWORD}"}}"#),
        );
        let cookie = signed_in.headers()["set-cookie"].to_str().unwrap();
        let cookie = cookie.split(';').next().unwrap();
        let ask = || {
            let mut given = write("/api/workspace/import-ticket", cookie, "");
            let body = given.body_mut().read_to_string().unwrap();
            let body: Value = serde_json::from_str(&body).unwrap();
            (given.status().as_u16(), body)
        };

        let send = |text: &str| {
            let test = Test::new();
            let mut parcel = test.parcel(&origin, 0);
            parcel.file = File::open(&path).unwrap();
            parcel.size = std::fs::metadata(&path).unwrap().len();
            parcel.ticket = ticket(text.to_owned()).unwrap();
            (test.sending.send(parcel, &LIMITS).unwrap(), test.notes())
        };
        // One the server never gave: refused before a byte of the file goes.
        let (refused, notes) = send(TICKET);
        assert_eq!((refused.status, notes.len()), (401, 0));
        assert_eq!(refused.body["error"]["code"], "not_signed_in");

        let (status, given) = ask();
        assert_eq!(status, 200, "{given}");
        let given = given["ticket"].as_str().unwrap().to_owned();
        let (answer, notes) = send(&given);
        assert_eq!(answer.status, 200, "{:?}", answer.body);
        assert_eq!(answer.body["you_were"], "Ada");
        assert_eq!(answer.body["members"][0]["name"], "Bo");
        assert_eq!(notes, [Going, Whole, Arrived]);
        // Used up; and the Workspace is not empty any more.
        assert_eq!(send(&given).0.status, 401);
        assert_eq!(ask().0, 409);
    }

    #[test]
    fn a_ticket_is_one_word_and_is_never_quoted() {
        assert_eq!(ticket(TICKET.to_owned()).unwrap().expose(), TICKET);
        for bad in [
            "".to_owned(),
            "two words".to_owned(),
            "line\r\nCookie: x".to_owned(),
            "tïcket".to_owned(),
            "x".repeat(600),
        ] {
            let error = ticket(bad.clone()).unwrap_err();
            assert!(!error.sent);
            assert!(bad.is_empty() || !error.message.contains(&bad), "{error:?}");
        }
        assert!(!format!("{:?}", ticket(TICKET.to_owned()).unwrap()).contains(TICKET));
    }

    #[test]
    fn what_the_page_gets_is_what_the_bridge_script_reads() {
        let answer = Answer {
            status: 409,
            body: serde_json::json!({"error":{"code":"not_empty"}}),
        };
        assert_eq!(
            serde_json::to_value(answer).unwrap(),
            serde_json::json!({"status":409,"body":{"error":{"code":"not_empty"}}})
        );
        assert_eq!(
            serde_json::to_value(NoAnswer::not_sent("No.")).unwrap(),
            serde_json::json!({"message":"No.","sent":false})
        );
    }

    #[test]
    fn there_is_one_sending_at_a_time() {
        let sender = Sender::default();
        assert!(!sender.stop(None), "nothing to stop");
        let first = Sending::new("a".to_owned());
        let slot = sender.begin(A, &first).unwrap();
        let second = Sending::new("b".to_owned());
        let refused = sender.begin(A, &second).err().unwrap();
        assert!(!refused.sent, "{}", refused.message);
        // Also to another server.
        assert!(sender.begin(B, &Sending::new("x".to_owned())).is_err());
        // Another one's stop does not touch it; its own does, and then there is room.
        sender.stop(Some("c"));
        assert!(sender.begin(A, &Sending::new("y".to_owned())).is_err());
        assert!(sender.stop(Some("a")));
        let slot2 = sender.begin(A, &second).unwrap();
        // The first one ends later: the second one keeps its place.
        drop(slot);
        assert!(sender.begin(A, &Sending::new("d".to_owned())).is_err());
        drop(slot2);
        assert!(sender.begin(A, &Sending::new("e".to_owned())).is_ok());
    }

    #[test]
    fn a_stop_that_comes_before_its_sending_is_not_lost() {
        // The page's two calls may reach the app in either order.
        let sender = Sender::default();
        assert!(sender.stop(Some("a")));
        let error = sender
            .begin(A, &Sending::new("a".to_owned()))
            .err()
            .unwrap();
        assert!(!error.sent && error.message.contains("stopped"));
        // Only that one.
        assert!(sender.begin(A, &Sending::new("b".to_owned())).is_ok());
    }

    #[test]
    fn while_the_server_has_not_answered_there_is_no_second_sending() {
        let (got_it, whole) = mpsc::channel();
        let (go, answer) = mpsc::channel::<()>();
        let (origin, server) = serve(move |mut conn| {
            conn.go_on();
            conn.take(MB);
            got_it.send(()).unwrap();
            answer.recv().unwrap();
            conn.answer("200 OK", r#"{"members":[]}"#);
        });
        let (sender, test) = (Sender::default(), Test::new());
        std::thread::scope(|scope| {
            let going = scope.spawn(|| {
                let _slot = sender.begin(A, &test.sending).unwrap();
                test.send(&origin, MB)
            });
            whole.recv().unwrap();
            // The page went away and came back.
            assert!(!sender.stop(None));
            let error = sender
                .begin(A, &Sending::new("2".to_owned()))
                .err()
                .unwrap();
            assert!(error.sent, "the page asks the server: {}", error.message);
            // It names the server, and stands in the way of that one only.
            assert!(error.message.contains("a.example.org"), "{}", error.message);
            drop(sender.begin(B, &Sending::new("4".to_owned())).unwrap());
            go.send(()).unwrap();
            assert_eq!(going.join().unwrap().unwrap().status, 200);
        });
        server.join().unwrap();
        assert!(sender.begin(A, &Sending::new("3".to_owned())).is_ok());
        assert_eq!(test.notes(), [Going, Whole, Arrived], "also with no page");
    }

    #[test]
    fn a_cancelled_move_is_not_waited_for_and_its_answer_says_nothing() {
        let (got_it, whole) = mpsc::channel();
        let (origin, server) = serve(move |mut conn| {
            conn.go_on();
            conn.take(MB);
            got_it.send(()).unwrap();
            // Until the app hangs up.
            conn.take(1)
        });
        let (sender, test) = (Sender::default(), Test::new());
        std::thread::scope(|scope| {
            let going = scope.spawn(|| {
                let _slot = sender.begin(A, &test.sending).unwrap();
                test.send(&origin, MB)
            });
            whole.recv().unwrap();
            sender.forget(B);
            assert!(sender.begin(A, &Sending::new("2".to_owned())).is_err());
            let cancelled = Instant::now();
            sender.forget(A);
            // There is room at once, and the wait ends.
            let slot = sender.begin(A, &Sending::new("3".to_owned()));
            let error = error(going.join().unwrap());
            let slot = slot.unwrap();
            assert!(cancelled.elapsed() < Duration::from_secs(2));
            assert!(error.sent, "the server may have it: {}", error.message);
            assert!(error.message.contains("cancelled"), "{}", error.message);
            // Its end does not take the place of the one that is on now.
            assert!(sender.begin(A, &Sending::new("5".to_owned())).is_err());
            drop(slot);
        });
        server.join().unwrap();
        assert_eq!(test.notes(), [Going, Whole]);
        // One that is still going is stopped by it.
        let sending = Sending::new("4".to_owned());
        let _slot = sender.begin(A, &sending).unwrap();
        sender.forget(A);
        assert!(sending.stop(), "it was stopped");
    }

    #[test]
    fn a_stop_that_comes_after_the_end_says_how_it_ended() {
        // The page's stop and the app's answer may cross: "in time" would tell the page that
        // the server has nothing.
        let sender = Sender::default();
        let ends = |id: &str, size, status: &'static str| {
            let (origin, server) = serve(move |mut conn| {
                conn.go_on();
                conn.take(size);
                conn.answer(status, r#"{"members":[]}"#);
            });
            let mut test = Test::new();
            test.sending = Sending::new(id.to_owned());
            let slot = sender.begin(A, &test.sending).unwrap();
            let answer = test.send(&origin, size);
            drop(slot);
            server.join().unwrap();
            answer.unwrap().status
        };
        assert_eq!(ends("in", MB, "200 OK"), 200);
        assert_eq!(ends("out", MB, "500 Internal Server Error"), 500);
        assert!(!sender.stop(Some("in")), "it answered 200");
        assert!(!sender.stop(Some("out")));
        // One that was stopped in time stays so.
        let stopped = Sending::new("stopped".to_owned());
        let slot = sender.begin(A, &stopped).unwrap();
        let refused = sender.begin(A, &Sending::new("refused".to_owned()));
        assert!(refused.is_err());
        assert!(sender.stop(Some("stopped")));
        drop(slot);
        assert!(sender.stop(Some("stopped")));
        // One that never began: its refusal is on its way to the page, and may say that the
        // file was sent.
        assert!(!sender.stop(Some("refused")));
        // What the app has not heard of was stopped before it came, and does not begin.
        assert!(sender.stop(Some("new")));
        assert!(!sender.stop(Some("in")));
        assert!(sender.begin(A, &Sending::new("new".to_owned())).is_err());
    }
}
