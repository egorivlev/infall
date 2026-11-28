//! The AI sidebar's Claude Code, as one thing the app holds (docs/specs/desktop.md, M7, M21
//! and "The sidebar's model"): its Conversations' files and folders, the sessions that read
//! them, the device's model, and the answer being written. No Tauri types.
//!
//! What a turn may do is decided here and nowhere else. Its input is what the page sent and
//! the origin of the window it came from; the page cannot give it files without the hold,
//! resume a session that read files without them, or name a model, because a turn's
//! [`RunRequest`] is only ever made here.
//!
//! A turn has two steps, so that it can be stopped from the moment it is accepted:
//! [`Sidebar::ask`] checks it and takes the one slot, at once, and gives a [`Turn`];
//! [`Turn::answer`] then runs Claude Code, blocking, wherever the caller likes. A cancel that
//! comes between the two ends the turn before Claude Code is started.
//!
//! Locks: one for each of the four things above. No method takes two at once, none is held
//! while `claude` runs, and none of the sidebar's own is held while an event is delivered; so
//! there is no order to keep. Whoever holds the [`Conversations`] from
//! [`conversations`](Sidebar::conversations) holds that lock only: let it go before asking.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Deserialize;

use crate::conversation::{Conversations, is_conversation_id};
use crate::model::ModelSetting;
use crate::sessions::HeldSessions;
use crate::{AiEvent, Cancel, Driver, RunRequest, Secret};

/// The file in the app's config directory that lists the sessions that read files.
pub const HELD_SESSIONS_FILE: &str = "claude-held-sessions.json";

/// The file in the app's config directory that holds the model the Member chose.
pub const MODEL_FILE: &str = "claude-model.json";

const NOT_INSTALLED: &str = "Claude Code is not installed on this computer.";
const BUSY: &str = "Another answer is still being written.";
const NOT_KEPT: &str = "Infall could not keep a note of this Conversation's files.";

/// Where `claude` is, asked again for every turn (production: [`crate::locate`]).
type Finder = Box<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// The answer being written: its id (the page's) and how to stop it.
type Active = Option<(String, Cancel)>;

/// Everything the AI sidebar's Claude Code needs between turns, and the policy of one turn.
pub struct Sidebar {
    find: Finder,
    /// Where turns keep their working directories and MCP config files; the Conversations'
    /// folders are under `conversations/` in it.
    work_root: PathBuf,
    /// The Conversations' files and folders (desktop.md, M21).
    conversations: Mutex<Conversations>,
    /// The Claude sessions that read the Member's files (desktop.md, M21); shared with the
    /// turn that records one.
    held: Arc<Mutex<HeldSessions>>,
    /// The model the Member chose (desktop.md, "The sidebar's model").
    model: Mutex<ModelSetting>,
    /// One answer at a time: there is one main window. Shared with the turn that holds it.
    active: Arc<Mutex<Active>>,
}

impl Sidebar {
    /// The sidebar with its work folder at `work_root` (production:
    /// [`crate::default_work_root`]) and its two files in the app's config directory `config`.
    /// What an earlier run of the app left of the Conversations' files is deleted now
    /// (desktop.md: "deleted … when the app starts").
    pub fn new(
        work_root: PathBuf,
        config: &Path,
        find: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
    ) -> Self {
        Self {
            find: Box::new(find),
            conversations: Mutex::new(Conversations::new(work_root.join("conversations"))),
            work_root,
            held: Arc::new(Mutex::new(HeldSessions::load(
                config.join(HELD_SESSIONS_FILE),
            ))),
            model: Mutex::new(ModelSetting::new(config.join(MODEL_FILE))),
            active: Arc::default(),
        }
    }

    /// The Conversations, locked: for the page's files and folders, and for forgetting them
    /// all when the page goes.
    pub fn conversations(&self) -> MutexGuard<'_, Conversations> {
        self.conversations.lock().unwrap()
    }

    /// The model the Member chose for Claude Code on this computer; `None` is Claude Code's own.
    pub fn model(&self) -> Option<String> {
        self.model.lock().unwrap().get()
    }

    /// Keeps the choice (`None`: Claude Code's own). A value that is not a model name is
    /// refused with a sentence, and nothing is written.
    pub fn set_model(&self, model: Option<&str>) -> Result<(), String> {
        self.model.lock().unwrap().set(model)
    }

    /// The first step of a turn, from the page's `request` in the window on `origin`: every
    /// check, and the slot taken, without waiting. `Err` is the one event that refuses it;
    /// `Ok` is the turn, which holds the slot until it is answered or dropped.
    pub fn ask(&self, request: SendRequest, origin: &str) -> Result<Turn, AiEvent> {
        let (id, conversation, mut request) =
            validate(request, origin).map_err(|message| error(&message))?;
        // A Conversation with files or a folder: what the turn may read (M21). Without one, or
        // with nothing in it, the turn is as before.
        request.access = match conversation {
            None => None,
            Some(c) => {
                let access = self.conversations().access(&c);
                // A Conversation with files is never run as a plain one.
                access.map_err(|sentence| error(&sentence))?
            }
        };
        // A session that read files is never resumed without them.
        let refusal = self.held.lock().unwrap().refusal(&request);
        if let Some(sentence) = refusal {
            return Err(error(sentence));
        }
        let with_files = request.access.is_some();
        // The device's choice of model, if any; the page's request cannot name one.
        request.model = self.model();
        let Some(bin) = (self.find)() else {
            return Err(error(NOT_INSTALLED));
        };
        let cancel = Cancel::new();
        let taken = {
            let mut active = self.active.lock().unwrap();
            let free = active.is_none();
            if free {
                *active = Some((id, cancel.clone()));
            }
            free
        };
        if !taken {
            return Err(error(BUSY));
        }
        let mut driver = Driver::new(bin);
        driver.work_root = self.work_root.clone();
        Ok(Turn {
            slot: Slot(self.active.clone()),
            driver,
            request,
            with_files,
            cancel,
            held: self.held.clone(),
        })
    }

    /// Stops the answer with this id, if it is the one being written (or accepted and not yet
    /// begun: then it is never begun).
    pub fn cancel(&self, id: &str) {
        if let Some((active, cancel)) = self.active.lock().unwrap().as_ref()
            && active == id
        {
            cancel.cancel();
        }
    }

    /// Stops the answer being written, whichever it is (the page went, the window closed, the
    /// app quits).
    pub fn cancel_all(&self) {
        if let Some((_, cancel)) = self.active.lock().unwrap().as_ref() {
            cancel.cancel();
        }
    }

    /// No answer is being written, nor accepted and waiting to be.
    pub fn is_idle(&self) -> bool {
        self.active.lock().unwrap().is_none()
    }
}

/// A turn [`Sidebar::ask`] accepted: it holds the one slot until it is answered or dropped,
/// a panic included. Only the sidebar makes one.
pub struct Turn {
    slot: Slot,
    driver: Driver,
    request: RunRequest,
    with_files: bool,
    cancel: Cancel,
    held: Arc<Mutex<HeldSessions>>,
}

impl Turn {
    /// The second step: runs Claude Code to the end of the answer, blocking, and delivers every
    /// event to `on_event` on this thread. A cancelled turn is stopped and says no more than
    /// what Claude Code had already written; one cancelled before this is called starts
    /// nothing.
    pub fn answer(self, on_event: &mut dyn FnMut(AiEvent)) {
        let Turn {
            slot: _slot,
            driver,
            request,
            with_files,
            cancel,
            held,
        } = self;
        driver.run(&request, &cancel, &mut |event| {
            // Kept before the page hears of the session, so it can never resume it unseen.
            if with_files
                && let AiEvent::Done {
                    session: Some(session),
                    ..
                } = &event
            {
                let recorded = held.lock().unwrap().record(session);
                if recorded.is_err() {
                    on_event(error(NOT_KEPT));
                    return;
                }
            }
            on_event(event);
        });
    }
}

/// Frees the turn's slot when dropped.
struct Slot(Arc<Mutex<Active>>);

impl Drop for Slot {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

fn error(message: &str) -> AiEvent {
    AiEvent::Error {
        message: message.to_owned(),
    }
}

// ---- the page's request ----------------------------------------------------------------

/// The `request` argument of `infallDesktop.claude.send`. Deliberately not `Debug`: it holds
/// the access token.
#[derive(Deserialize)]
pub struct SendRequest {
    pub id: String,
    pub prompt: String,
    pub system: String,
    #[serde(default)]
    pub resume: Option<String>,
    /// The Conversation whose files and folder the run may read (desktop.md, M21).
    #[serde(default)]
    pub conversation: Option<String>,
    pub tools: Tools,
}

#[derive(Deserialize)]
pub struct Tools {
    pub url: String,
    pub token: String,
}

const MAX_PROMPT_BYTES: usize = 400_000;
const MAX_SYSTEM_BYTES: usize = 60_000;

/// Checks a request before anything is started: its id, the Conversation it names (if any)
/// and the run, which has no `access` yet. The error is a plain sentence for the sidebar; it
/// never quotes the request.
pub(crate) fn validate(
    request: SendRequest,
    origin: &str,
) -> Result<(String, Option<String>, RunRequest), String> {
    const MALFORMED: &str = "The desktop app received a request it cannot run.";
    let SendRequest {
        id,
        prompt,
        system,
        resume,
        conversation,
        tools,
    } = request;
    if conversation
        .as_deref()
        .is_some_and(|c| !is_conversation_id(c))
    {
        return Err(MALFORMED.into());
    }
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return Err(MALFORMED.into());
    }
    if prompt.trim().is_empty() {
        return Err("There is no message to send.".into());
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return Err("The message is too long to send.".into());
    }
    // The system text becomes a command-line argument: bounded, and no NUL.
    if system.len() > MAX_SYSTEM_BYTES || system.contains('\0') {
        return Err(MALFORMED.into());
    }
    if let Some(session) = &resume {
        let plausible = session.starts_with(|c: char| c.is_ascii_alphanumeric())
            && session.len() <= 128
            && session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if !plausible {
            return Err(MALFORMED.into());
        }
    }
    // Claude Code is only ever pointed at the tool endpoint of the server this window shows.
    if tools.url != format!("{origin}/mcp") {
        return Err(MALFORMED.into());
    }
    let token_ok = !tools.token.is_empty()
        && tools.token.len() <= 512
        && tools.token.chars().all(|c| c.is_ascii_graphic());
    if !token_ok {
        return Err(MALFORMED.into());
    }
    Ok((
        id,
        conversation,
        RunRequest {
            prompt,
            system,
            resume,
            tools_url: tools.url,
            tools_token: Secret::new(tools.token),
            access: None,
            // Set by `Sidebar::ask` from the device's choice; the page cannot name a model here.
            model: None,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://infall.example.org";

    fn request() -> SendRequest {
        SendRequest {
            id: "turn-1".into(),
            prompt: "What is here?".into(),
            system: "You are in Infall.".into(),
            resume: None,
            conversation: None,
            tools: Tools {
                url: format!("{ORIGIN}/mcp"),
                token: "infall_pat_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".into(),
            },
        }
    }

    fn rejects(change: impl FnOnce(&mut SendRequest)) -> String {
        let mut r = request();
        change(&mut r);
        let token = r.tools.token.clone();
        let prompt = r.prompt.clone();
        let message = validate(r, ORIGIN)
            .map(|_| ())
            .expect_err("the request was accepted");
        assert!(
            token.is_empty() || !message.contains(&token),
            "the error quotes the token"
        );
        assert!(prompt.trim().is_empty() || !message.contains(&prompt));
        message
    }

    #[test]
    fn a_good_request_passes_through_unchanged() {
        let mut r = request();
        r.resume = Some("0b9f6c1e-1111-4222-8333-444455556666".into());
        r.conversation = Some("conv_1-A".into());
        let (id, conversation, run) = validate(r, ORIGIN).ok().unwrap();
        assert_eq!(id, "turn-1");
        assert_eq!(conversation.as_deref(), Some("conv_1-A"));
        assert!(run.access.is_none(), "only the app adds what it may read");
        assert_eq!(run.prompt, "What is here?");
        assert_eq!(run.system, "You are in Infall.");
        assert_eq!(
            run.resume.as_deref(),
            Some("0b9f6c1e-1111-4222-8333-444455556666")
        );
        assert_eq!(run.tools_url, "https://infall.example.org/mcp");
        assert_eq!(
            run.tools_token.expose(),
            "infall_pat_abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG"
        );
    }

    #[test]
    fn the_request_json_of_the_web_ui_deserialises() {
        let r: SendRequest = serde_json::from_str(
            r#"{"id":"a","prompt":"p","system":"s","tools":{"url":"https://infall.example.org/mcp","token":"t"}}"#,
        )
        .unwrap();
        assert!(r.resume.is_none());
        assert!(r.conversation.is_none());
        assert!(validate(r, ORIGIN).is_ok());
    }

    #[test]
    fn the_tool_endpoint_must_be_the_configured_servers() {
        for other in [
            "https://evil.example/mcp",
            "http://infall.example.org/mcp",
            "https://infall.example.org/mcp/",
            "https://infall.example.org/mcp?x=1",
            "https://infall.example.org/other",
            "https://infall.example.org@evil.example/mcp",
            "https://infall.example.org",
            "",
        ] {
            rejects(|r| r.tools.url = other.into());
        }
    }

    #[test]
    fn malformed_requests_are_refused() {
        rejects(|r| r.id = String::new());
        rejects(|r| r.id = "x".repeat(129));
        rejects(|r| r.id = "a\nb".into());
        assert_eq!(
            rejects(|r| r.prompt = "  \n ".into()),
            "There is no message to send."
        );
        assert_eq!(
            rejects(|r| r.prompt = "x".repeat(MAX_PROMPT_BYTES + 1)),
            "The message is too long to send."
        );
        rejects(|r| r.system = "x".repeat(MAX_SYSTEM_BYTES + 1));
        rejects(|r| r.system = "a\0b".into());
        // A session id is letters, digits, `-` and `_`: starting with a letter or digit: it can
        // never look like an option.
        for bad in [
            "",
            "--dangerously-skip-permissions",
            "a b",
            "a=b",
            "../x",
            "é",
        ] {
            rejects(|r| r.resume = Some(bad.into()));
        }
        rejects(|r| r.resume = Some("x".repeat(129)));
        for bad in ["", "has space", "line\nbreak", "ünï"] {
            rejects(|r| r.tools.token = bad.into());
        }
        rejects(|r| r.tools.token = "x".repeat(513));
        // A Conversation id never names a path.
        for bad in ["", "../x", "a/b", "a b", "é", &"x".repeat(65)] {
            rejects(|r| r.conversation = Some(bad.to_string()));
        }
    }
}
