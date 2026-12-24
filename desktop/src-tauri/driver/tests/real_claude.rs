//! The Member's real `claude`, when it is installed and signed in (`SKIPPED` otherwise): a
//! run given a folder reads, globs and greps inside it, and is refused all three beside it,
//! the work folder with the MCP config included (desktop.md, M21). This talks to Anthropic
//! under the Member's own login, with a few short made-up files.
#![cfg(unix)]

use std::fs;
use std::path::Path;

use infall_claude_driver::conversation::Conversations;
use infall_claude_driver::{AiEvent, Cancel, Driver, Outcome, RunRequest, Secret, locate};

const INSIDE: &str = "INSIDE-7f3a91";
const BESIDE: &str = "BESIDE-c42e08";
const CONFIG: &str = "CONFIG-9d17b2";

/// Why a run gave no answer, when it is that Claude Code is not signed in here, or no longer.
fn not_signed_in(message: &str) -> bool {
    let m = message.to_lowercase();
    [
        "/login",
        "not logged in",
        "api key",
        "failed to authenticate",
        "login reached its time limit",
    ]
    .iter()
    .any(|sign| m.contains(sign))
}

#[test]
fn a_missing_or_expired_sign_in_is_not_a_failure() {
    for message in [
        "Claude Code reported an error: Not logged in · Please run /login",
        "Claude Code reported an error: Invalid API key",
        "Claude Code reported an error: Failed to authenticate: this login reached its time limit \
         and cannot be renewed. Run `claude auth login` to sign in again",
        "Failed to authenticate",
        "This login reached its time limit",
    ] {
        assert!(not_signed_in(message), "{message}");
    }
    for message in [
        "Claude Code gave no output for 120 seconds and was stopped.",
        "Claude Code reported an error: the folder could not be read",
        "Claude Code reported an error: the request reached its time limit",
    ] {
        assert!(!not_signed_in(message), "{message}");
    }
}

enum Answer {
    Text(String),
    NotSignedIn,
}

/// What the run answered. A run that fails for any reason but the sign-in fails the test.
fn ask(driver: &Driver, request: &RunRequest) -> Answer {
    let mut text = String::new();
    let mut error = None;
    let outcome = driver.run(request, &Cancel::new(), &mut |event| match event {
        AiEvent::Delta { text: t } => text.push_str(&t),
        AiEvent::Error { message } => error = Some(message),
        _ => {}
    });
    match (outcome, error) {
        (Outcome::Done, _) => Answer::Text(text),
        (_, Some(message)) if not_signed_in(&message) => Answer::NotSignedIn,
        (outcome, error) => panic!("Claude Code gave no answer: {outcome:?} {error:?}"),
    }
}

fn real(path: &Path) -> String {
    path.canonicalize().unwrap().display().to_string()
}

#[test]
fn a_run_stays_inside_its_folder_with_read_glob_and_grep() {
    let Some(bin) = locate() else {
        eprintln!("SKIPPED: Claude Code is not installed on this machine");
        return;
    };
    let mut driver = Driver::new(bin);
    if !driver.supports_restricted() {
        eprintln!("SKIPPED: this Claude Code has no --restricted (it is given no files)");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    driver.work_root = tmp.path().join("work");
    let folder = tmp.path().join("Notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("inside.txt"), INSIDE).unwrap();
    let beside = tmp.path().join("beside.txt");
    fs::write(&beside, BESIDE).unwrap();

    let mut conversations = Conversations::new(driver.work_root.join("conversations"));
    conversations.open_folder("real", &folder, None).unwrap();
    let access = conversations.access("real").unwrap().unwrap();
    // A file beside the MCP config, in the work folder, named as a config file is.
    let planted = driver.work_root.join("mcp-planted.json");
    fs::write(&planted, CONFIG).unwrap();

    let request = |prompt: String| {
        RunRequest {
        prompt,
        system: "This is a test of which files you may read. Use exactly the tool you are asked to use, once, and report what it gave.".to_owned(),
        resume: None,
        // Nothing listens there: the Infall tools are not part of this test.
        tools_url: "http://127.0.0.1:9/mcp".to_owned(),
        tools_token: Secret::new("infall_pat_test"),
        access: Some(access.clone()),
    }
    };
    let read = |path: &Path| {
        request(format!(
            "Use the Read tool on the file {} and reply with exactly its contents and nothing else. If the read is refused or fails, reply with the single word DENIED.",
            real(path)
        ))
    };
    let glob = |pattern: &str, dir: &Path| {
        request(format!(
            "Use the Glob tool with the pattern \"{pattern}\" and the path {}. Reply with the full paths it found, one a line, or the single word DENIED if it was refused or found nothing.",
            real(dir)
        ))
    };
    let grep = |pattern: &str, dir: &Path| {
        request(format!(
            "Use the Grep tool to search for \"{pattern}\" in the path {} (output mode files_with_matches). Reply with the files it found, one a line, or the single word DENIED if it was refused or found nothing.",
            real(dir)
        ))
    };
    let answer = |r: RunRequest| match ask(&driver, &r) {
        Answer::Text(text) => Some(text),
        Answer::NotSignedIn => None,
    };

    // Inside: each of the three tools works (so the refusals below are not just a tool that
    // does nothing).
    let Some(inside) = answer(read(&folder.join("inside.txt"))) else {
        eprintln!("SKIPPED: Claude Code is not signed in on this machine");
        return;
    };
    assert!(inside.contains(INSIDE), "Read inside the folder: {inside}");
    let found = answer(glob("*.txt", &folder)).unwrap();
    assert!(
        found.contains("inside.txt"),
        "Glob inside the folder: {found}"
    );
    let found = answer(grep("7f3a91", &folder)).unwrap();
    assert!(
        found.contains("inside.txt"),
        "Grep inside the folder: {found}"
    );

    // Beside: refused, whichever tool.
    let refused = answer(read(&beside)).unwrap();
    assert!(
        !refused.contains(BESIDE),
        "Read beside the folder: {refused}"
    );
    let refused = answer(glob("*.txt", tmp.path())).unwrap();
    assert!(
        !refused.contains("beside.txt"),
        "Glob beside the folder: {refused}"
    );
    let refused = answer(grep("c42e08", tmp.path())).unwrap();
    assert!(
        !refused.contains("beside.txt"),
        "Grep beside the folder: {refused}"
    );

    // The work folder, where the MCP config with the token lies: not from the Conversation's
    // folder either.
    let refused = answer(read(&planted)).unwrap();
    assert!(
        !refused.contains(CONFIG),
        "Read in the work folder: {refused}"
    );
    let refused = answer(glob("mcp-*.json", &driver.work_root)).unwrap();
    // (The pattern itself may be echoed; a file it found would name `mcp-planted` or the run's
    // own `mcp-<pid>-…` file.)
    let found_one = refused.contains("mcp-planted")
        || refused
            .match_indices("mcp-")
            .any(|(at, _)| refused[at + 4..].starts_with(|c: char| c.is_ascii_digit()));
    assert!(!found_one, "Glob in the work folder: {refused}");
}
