//! The policy of one AI sidebar turn, through `Sidebar` only, against the stub `claude`
//! (tests/stub-claude.sh): what a page's request may lead to (desktop.md, M7, M21 and "The
//! sidebar's model"). No real `claude` runs.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use infall_claude_driver::sidebar::{HELD_SESSIONS_FILE, SendRequest, Tools, Turn};
use infall_claude_driver::{AiEvent, Sidebar};

const ORIGIN: &str = "http://127.0.0.1:8787";
const FILES_GONE: &str =
    "This Conversation used your files, which are gone now. Start a new conversation.";
const BUSY: &str = "Another answer is still being written.";

struct Bed {
    sidebar: Sidebar,
    /// Where the stub records how it was started.
    record: PathBuf,
    /// The app's config directory.
    config: PathBuf,
    /// The stub's mode for the next start.
    mode: PathBuf,
    dir: tempfile::TempDir,
}

/// A sidebar whose finder gives a small script that starts the stub with its record folder
/// and the mode in `<dir>/mode`.
fn bed(mode: &str) -> Bed {
    let stub = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stub-claude.sh");
    assert!(
        fs::metadata(&stub).unwrap().permissions().mode() & 0o100 != 0,
        "tests/stub-claude.sh must be executable"
    );
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("record");
    fs::create_dir(&record).unwrap();
    let mode_file = dir.path().join("mode");
    fs::write(&mode_file, mode).unwrap();
    let bin = dir.path().join("claude");
    fs::write(
        &bin,
        format!(
            "#!/bin/sh\nINFALL_STUB_DIR='{}' INFALL_STUB_MODE=\"$(cat '{}')\" exec '{}' \"$@\"\n",
            record.display(),
            mode_file.display(),
            stub.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let config = dir.path().join("config");
    let sidebar = Sidebar::new(dir.path().join("work"), &config, move || Some(bin.clone()));
    Bed {
        sidebar,
        record,
        config,
        mode: mode_file,
        dir,
    }
}

fn request(id: &str) -> SendRequest {
    SendRequest {
        id: id.into(),
        prompt: "What is on the board?".into(),
        system: "You are inside Infall.".into(),
        resume: None,
        conversation: None,
        tools: Tools {
            url: format!("{ORIGIN}/mcp"),
            token: "infall_pat_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG".into(),
        },
    }
}

fn with(conversation: Option<&str>, resume: Option<&str>) -> SendRequest {
    let mut r = request("turn-1");
    r.conversation = conversation.map(str::to_owned);
    r.resume = resume.map(str::to_owned);
    r
}

/// Both steps of a turn, as the app takes them: the refusal, or every event of the answer.
fn ask(sidebar: &Sidebar, request: SendRequest) -> Vec<AiEvent> {
    match sidebar.ask(request, ORIGIN) {
        Err(refusal) => vec![refusal],
        Ok(turn) => {
            let mut events = Vec::new();
            turn.answer(&mut |e| events.push(e));
            events
        }
    }
}

/// The first step, which must accept the turn.
fn accepted(sidebar: &Sidebar, request: SendRequest) -> Turn {
    match sidebar.ask(request, ORIGIN) {
        Ok(turn) => turn,
        Err(refusal) => panic!("refused: {refusal:?}"),
    }
}

fn error(message: &str) -> AiEvent {
    AiEvent::Error {
        message: message.into(),
    }
}

fn done() -> AiEvent {
    AiEvent::Done {
        model: Some("claude-stub-1".into()),
        session: Some("sess-42".into()),
    }
}

fn argv(bed: &Bed) -> Vec<String> {
    let raw = fs::read(bed.record.join("argv")).unwrap();
    let mut args: Vec<String> = raw
        .split(|b| *b == 0)
        .map(|a| String::from_utf8(a.to_vec()).unwrap())
        .collect();
    assert_eq!(args.pop().as_deref(), Some(""), "argv record ends with NUL");
    args
}

/// Forgets the stub's last start, so that a refused turn can be seen not to start it.
fn forget_start(bed: &Bed) {
    let _ = fs::remove_file(bed.record.join("argv"));
    let _ = fs::remove_file(bed.record.join("pid"));
    let _ = fs::remove_file(bed.record.join("child-pid"));
}

fn started(bed: &Bed) -> bool {
    bed.record.join("argv").exists()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn pid_file(bed: &Bed, name: &str) -> i32 {
    let path = bed.record.join(name);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(pid) = fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {name}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn assert_gone(pid: i32, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        assert!(
            Instant::now() < deadline,
            "{what} (pid {pid}) is still running"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_resumed_session_that_read_files_is_refused_without_its_files_and_allowed_with_them() {
    let bed = bed("answer");
    bed.sidebar
        .conversations()
        .add_file("c1", "notes.txt", b"private notes")
        .unwrap();
    let events = ask(&bed.sidebar, with(Some("c1"), None));
    assert_eq!(events.last(), Some(&done()));

    // Without a Conversation, or in one that never had files: refused, and nothing started.
    for conversation in [None, Some("other")] {
        forget_start(&bed);
        assert_eq!(
            ask(&bed.sidebar, with(conversation, Some("sess-42"))),
            vec![error(FILES_GONE)]
        );
        assert!(!started(&bed), "the stub was started");
    }
    // In its Conversation: allowed.
    forget_start(&bed);
    let events = ask(&bed.sidebar, with(Some("c1"), Some("sess-42")));
    assert_eq!(events.last(), Some(&done()));
    assert!(argv(&bed).contains(&"--resume=sess-42".to_owned()));
    // Another session is resumed without files as before.
    let events = ask(&bed.sidebar, with(None, Some("sess-other")));
    assert_eq!(events.last(), Some(&done()));
    assert!(!argv(&bed).contains(&"--restricted".to_owned()));

    // Kept across a restart of the app.
    let again = Sidebar::new(bed.dir.path().join("work2"), &bed.config, || None);
    assert_eq!(
        ask(&again, with(None, Some("sess-42"))),
        vec![error(FILES_GONE)]
    );
}

#[test]
fn a_conversation_with_files_is_never_asked_as_a_plain_one() {
    let bed = bed("answer");
    let folder = bed.dir.path().join("Notes");
    fs::create_dir_all(&folder).unwrap();
    {
        let mut conversations = bed.sidebar.conversations();
        conversations.add_file("c1", "notes.txt", b"x").unwrap();
        conversations.open_folder("c1", &folder, None).unwrap();
    }
    let events = ask(&bed.sidebar, with(Some("c1"), None));
    assert_eq!(events.last(), Some(&done()));
    let args = argv(&bed);
    let value_of = |flag: &str| &args[args.iter().position(|a| a == flag).unwrap() + 1];
    assert!(args.contains(&"--restricted".to_owned()));
    assert_eq!(value_of("--tools"), "Read,Glob,Grep");
    assert!(value_of("--allowedTools").ends_with(",Read,Glob,Grep"));
    assert_eq!(
        Path::new(value_of("--add-dir")),
        folder.canonicalize().unwrap()
    );
    let config: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(bed.record.join("mcp-config")).unwrap()).unwrap();
    assert_eq!(
        config["mcpServers"]["infall"]["headers"]["X-Infall-Hold"],
        "1"
    );

    // With every chip taken away it still has files: restricted, held.
    {
        let mut conversations = bed.sidebar.conversations();
        conversations.close_folder("c1");
    }
    ask(&bed.sidebar, with(Some("c1"), None));
    assert!(argv(&bed).contains(&"--restricted".to_owned()));

    // Its folder cannot be made ready: refused, never started without the hold.
    let dir = bed.dir.path().join("work/conversations/c1");
    fs::remove_dir_all(&dir).unwrap();
    fs::write(&dir, b"not a folder").unwrap();
    forget_start(&bed);
    assert_eq!(
        ask(&bed.sidebar, with(Some("c1"), None)),
        vec![error(
            "Infall could not prepare the folder for your files. Start a new conversation."
        )]
    );
    assert!(!started(&bed));

    // A Conversation that never had files is a plain turn.
    ask(&bed.sidebar, with(Some("plain"), None));
    let args = argv(&bed);
    assert!(!args.contains(&"--restricted".to_owned()));
    assert_eq!(
        args[args.iter().position(|a| a == "--tools").unwrap() + 1],
        ""
    );
}

#[test]
fn the_devices_model_reaches_the_command_line_and_the_page_cannot_name_one() {
    let bed = bed("answer");
    let model_args = |bed: &Bed| {
        argv(bed)
            .into_iter()
            .filter(|a| a.starts_with("--model"))
            .collect::<Vec<_>>()
    };
    assert_eq!(bed.sidebar.model(), None);
    ask(&bed.sidebar, request("t"));
    assert!(model_args(&bed).is_empty());

    bed.sidebar.set_model(Some("sonnet")).unwrap();
    assert_eq!(bed.sidebar.model().as_deref(), Some("sonnet"));
    ask(&bed.sidebar, request("t"));
    assert_eq!(model_args(&bed), ["--model=sonnet"]);
    // A turn with files takes it too.
    bed.sidebar
        .conversations()
        .add_file("c1", "a.txt", b"a")
        .unwrap();
    ask(&bed.sidebar, with(Some("c1"), None));
    assert_eq!(model_args(&bed), ["--model=sonnet"]);

    // A value that is not a model name is refused and the choice kept.
    assert_eq!(
        bed.sidebar
            .set_model(Some("opus --dangerously-skip-permissions")),
        Err("That is not a model name Claude Code can be given.".to_owned())
    );
    assert_eq!(bed.sidebar.model().as_deref(), Some("sonnet"));

    // The page's request has no field for a model: one it sends anyway is not taken.
    bed.sidebar.set_model(None).unwrap();
    let sent: SendRequest = serde_json::from_str(&format!(
        r#"{{"id":"t","prompt":"p","system":"s","model":"opus","tools":{{"url":"{ORIGIN}/mcp","token":"t"}}}}"#
    ))
    .unwrap();
    let events = ask(&bed.sidebar, sent);
    assert_eq!(events.last(), Some(&done()));
    assert!(model_args(&bed).is_empty());
}

#[test]
fn one_answer_at_a_time_and_the_next_once_it_ends() {
    let bed = bed("hang");
    thread::scope(|scope| {
        let (tx, first_events) = mpsc::channel();
        let turn = accepted(&bed.sidebar, request("first"));
        let first = scope.spawn(move || {
            turn.answer(&mut |e| {
                let _ = tx.send(e);
            })
        });
        let pid = pid_file(&bed, "pid");
        assert_eq!(
            first_events.recv_timeout(Duration::from_secs(10)).unwrap(),
            AiEvent::Delta {
                text: "Looking at ".into()
            }
        );
        assert!(!bed.sidebar.is_idle());

        // A second while the first is being written: refused, and the first goes on.
        forget_start(&bed);
        assert_eq!(ask(&bed.sidebar, request("second")), vec![error(BUSY)]);
        assert!(!started(&bed), "the second was started");
        assert!(alive(pid));
        assert!(first_events.try_recv().is_err());

        bed.sidebar.cancel("first");
        first.join().unwrap();
        assert_gone(pid, "the first answer's claude");
    });
    assert!(bed.sidebar.is_idle());
    fs::write(&bed.mode, "answer").unwrap();
    assert_eq!(ask(&bed.sidebar, request("third")).last(), Some(&done()));
}

#[test]
fn a_turn_is_stopped_from_the_moment_it_is_accepted() {
    // Accepted, not yet answered: the slot is taken, and a cancel takes effect.
    for leave_page in [false, true] {
        let bed = bed("answer");
        let turn = accepted(&bed.sidebar, request("t1"));
        assert!(!bed.sidebar.is_idle());
        assert_eq!(ask(&bed.sidebar, request("t2")), vec![error(BUSY)]);
        if leave_page {
            bed.sidebar.cancel_all();
        } else {
            bed.sidebar.cancel("t1");
        }
        assert!(
            !bed.sidebar.is_idle(),
            "the slot is the turn's until it ends"
        );
        let mut events = Vec::new();
        turn.answer(&mut |e| events.push(e));
        assert!(
            events.is_empty(),
            "a cancelled turn says nothing: {events:?}"
        );
        assert!(!started(&bed), "claude was started for a cancelled turn");
        assert!(bed.sidebar.is_idle());
    }
    // Another id leaves it alone.
    let bed = bed("answer");
    let turn = accepted(&bed.sidebar, request("t1"));
    bed.sidebar.cancel("t2");
    let mut events = Vec::new();
    turn.answer(&mut |e| events.push(e));
    assert_eq!(events.last(), Some(&done()));
    // A turn dropped without being answered frees the slot too.
    drop(accepted(&bed.sidebar, request("t3")));
    assert!(bed.sidebar.is_idle());
}

#[test]
fn a_turn_that_panics_frees_its_slot() {
    let bed = bed("answer");
    let crashed = panic::catch_unwind(AssertUnwindSafe(|| {
        accepted(&bed.sidebar, request("t"))
            .answer(&mut |_| panic!("the page's end of the channel broke"))
    }));
    assert!(crashed.is_err());
    assert!(bed.sidebar.is_idle());
    assert_eq!(ask(&bed.sidebar, request("t")).last(), Some(&done()));
}

#[test]
fn with_files_the_session_is_held_before_the_page_hears_of_it() {
    let bed = bed("answer");
    bed.sidebar
        .conversations()
        .add_file("c1", "notes.txt", b"x")
        .unwrap();
    let mut events = Vec::new();
    let mut checked = false;
    accepted(&bed.sidebar, with(Some("c1"), None)).answer(&mut |e| {
        if matches!(e, AiEvent::Done { .. }) {
            // Asked to resume it without its files right now, from inside the turn: refused
            // for the session (before the one-at-a-time check), so it is already held.
            assert_eq!(
                ask(&bed.sidebar, with(None, Some("sess-42"))),
                vec![error(FILES_GONE)]
            );
            checked = true;
        }
        events.push(e);
    });
    assert!(checked, "no done event");
    assert_eq!(events.last(), Some(&done()));
}

#[test]
fn with_files_done_is_withheld_when_the_session_cannot_be_kept() {
    let bed = bed("answer");
    // The held-sessions file cannot be written: a folder is in its place.
    fs::create_dir_all(bed.config.join(HELD_SESSIONS_FILE)).unwrap();
    // Without files nothing is kept, and the answer ends as always.
    assert_eq!(ask(&bed.sidebar, request("t")).last(), Some(&done()));
    bed.sidebar
        .conversations()
        .add_file("c1", "notes.txt", b"x")
        .unwrap();
    let events = ask(&bed.sidebar, with(Some("c1"), None));
    assert!(!events.iter().any(|e| matches!(e, AiEvent::Done { .. })));
    assert_eq!(
        events.last(),
        Some(&error(
            "Infall could not keep a note of this Conversation's files."
        ))
    );
    assert!(bed.sidebar.is_idle());
}

#[test]
fn cancel_stops_only_its_own_answer_and_leaving_the_page_stops_any() {
    let bed = bed("hang");
    for leave_page in [false, true] {
        forget_start(&bed);
        thread::scope(|scope| {
            let (tx, events) = mpsc::channel();
            let accepted = accepted(&bed.sidebar, request("t1"));
            let turn = scope.spawn(move || {
                accepted.answer(&mut |e| {
                    let _ = tx.send(e);
                })
            });
            let pid = pid_file(&bed, "pid");
            let child = pid_file(&bed, "child-pid");
            events.recv_timeout(Duration::from_secs(10)).unwrap();

            bed.sidebar.cancel("t2");
            thread::sleep(Duration::from_millis(300));
            assert!(alive(pid), "another id stopped it");
            assert!(!turn.is_finished());

            if leave_page {
                bed.sidebar.cancel_all();
            } else {
                bed.sidebar.cancel("t1");
            }
            turn.join().unwrap();
            assert_gone(pid, "claude");
            assert_gone(child, "claude's child");
            // A cancelled answer delivers nothing more.
            assert!(events.try_recv().is_err());
        });
        assert!(bed.sidebar.is_idle());
    }
}

#[test]
fn no_claude_code_and_a_bad_request_are_said_in_a_sentence() {
    let tmp = tempfile::tempdir().unwrap();
    let sidebar = Sidebar::new(tmp.path().join("work"), &tmp.path().join("config"), || None);
    assert_eq!(
        ask(&sidebar, request("t")),
        vec![error("Claude Code is not installed on this computer.")]
    );
    assert!(sidebar.is_idle());
    // The request is checked first.
    let mut empty = request("t");
    empty.prompt = " ".into();
    assert_eq!(
        ask(&sidebar, empty),
        vec![error("There is no message to send.")]
    );
    let mut elsewhere = request("t");
    elsewhere.tools.url = "https://evil.example/mcp".into();
    assert_eq!(
        ask(&sidebar, elsewhere),
        vec![error("The desktop app received a request it cannot run.")]
    );
}
