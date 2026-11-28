//! Claude sessions that read the Member's files (desktop.md, M21: "A session that read files
//! is never resumed without them"). Their ids are kept in an owner-only file, newest last, at
//! most [`MAX_HELD_SESSIONS`], so that the rule holds across a restart too. No Tauri types.

use std::collections::VecDeque;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::RunRequest;

/// At most this many session ids are kept; the oldest go first.
pub const MAX_HELD_SESSIONS: usize = 1000;

/// What a run that would resume such a session without its files is told.
pub const FILES_GONE: &str =
    "This Conversation used your files, which are gone now. Start a new conversation.";

/// The session ids that runs with files returned.
pub struct HeldSessions {
    path: PathBuf,
    ids: VecDeque<String>,
    /// The file is there but could not be read: which sessions read files is unknown, so
    /// every resume is refused until a fresh file is written.
    unreadable: bool,
}

impl HeldSessions {
    /// The ids kept at `path`: none when there is no file; a file that is there but cannot
    /// be read or understood makes every resume refused (see [`refusal`](Self::refusal)).
    pub fn load(path: PathBuf) -> Self {
        let read = match fs::read_to_string(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(Vec::new()),
            Err(_) => None,
            Ok(text) => serde_json::from_str::<Vec<String>>(&text).ok(),
        };
        let unreadable = read.is_none();
        let mut ids: VecDeque<String> = read.unwrap_or_default().into();
        while ids.len() > MAX_HELD_SESSIONS {
            ids.pop_front();
        }
        Self {
            path,
            ids,
            unreadable,
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|kept| kept == id)
    }

    /// Keeps `id` (as the newest) and writes the file again.
    pub fn record(&mut self, id: &str) -> io::Result<()> {
        if id.is_empty() {
            return Ok(());
        }
        self.ids.retain(|kept| kept != id);
        self.ids.push_back(id.to_owned());
        while self.ids.len() > MAX_HELD_SESSIONS {
            self.ids.pop_front();
        }
        self.save()?;
        self.unreadable = false;
        Ok(())
    }

    /// Why `request` may not run: it resumes a session that read files and has no files
    /// (no Conversation with the mark) to go with it.
    pub fn refusal(&self, request: &RunRequest) -> Option<&'static str> {
        match &request.resume {
            Some(_) if self.unreadable => Some(FILES_GONE),
            Some(id) if request.access.is_none() && self.contains(id) => Some(FILES_GONE),
            _ => None,
        }
    }

    /// Written to a new owner-only file beside it, then put in its place.
    fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = with_suffix(&self.path, ".tmp");
        let _ = fs::remove_file(&tmp);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        let list: Vec<&String> = self.ids.iter().collect();
        let json = serde_json::to_string(&list).map_err(io::Error::other)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &self.path)
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, Secret};

    fn request(resume: Option<&str>, access: bool) -> RunRequest {
        RunRequest {
            prompt: "p".into(),
            system: "s".into(),
            resume: resume.map(str::to_owned),
            tools_url: "http://localhost:8787/mcp".into(),
            tools_token: Secret::new("t"),
            access: access.then(|| Access {
                cwd: "/w/conversations/c".into(),
                folder: None,
                files: Vec::new(),
            }),
            model: None,
        }
    }

    #[test]
    fn a_session_that_read_files_is_resumed_only_with_them_and_kept_across_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config").join("held-sessions.json");
        let mut held = HeldSessions::load(path.clone());
        assert!(!held.contains("s1"));
        held.record("s1").unwrap();
        held.record("").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Started again: still known.
        let held = HeldSessions::load(path.clone());
        assert!(held.contains("s1"));
        assert_eq!(held.refusal(&request(Some("s1"), false)), Some(FILES_GONE));
        assert_eq!(held.refusal(&request(Some("s1"), true)), None);
        assert_eq!(held.refusal(&request(Some("other"), false)), None);
        assert_eq!(held.refusal(&request(None, false)), None);
    }

    #[test]
    fn only_the_newest_thousand_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("held.json");
        let mut held = HeldSessions::load(path.clone());
        for i in 0..=MAX_HELD_SESSIONS {
            held.ids.push_back(format!("s{i}"));
        }
        held.record("s0").unwrap(); // seen again: now the newest
        let again = HeldSessions::load(path);
        assert_eq!(again.ids.len(), MAX_HELD_SESSIONS);
        assert!(again.contains("s0"));
        assert!(!again.contains("s1"), "the oldest went");
        assert!(again.contains(&format!("s{MAX_HELD_SESSIONS}")));
    }

    #[test]
    fn a_file_that_cannot_be_read_refuses_every_resume_until_a_fresh_one_is_written() {
        let tmp = tempfile::tempdir().unwrap();
        // Missing: an empty list, nothing refused.
        let missing = HeldSessions::load(tmp.path().join("missing.json"));
        assert_eq!(missing.refusal(&request(Some("any"), false)), None);
        // There, but not a list of ids (or not readable at all: a folder in its place).
        let bad = tmp.path().join("bad.json");
        fs::write(&bad, "not json").unwrap();
        let folder = tmp.path().join("folder.json");
        fs::create_dir(&folder).unwrap();
        for path in [bad.clone(), folder] {
            let held = HeldSessions::load(path);
            for access in [false, true] {
                assert_eq!(
                    held.refusal(&request(Some("any"), access)),
                    Some(FILES_GONE)
                );
            }
            assert_eq!(
                held.refusal(&request(None, false)),
                None,
                "a new session is fine"
            );
        }
        // Once the app writes a fresh file, only its own ids count again.
        let mut held = HeldSessions::load(bad.clone());
        held.record("s1").unwrap();
        assert_eq!(held.refusal(&request(Some("other"), false)), None);
        assert_eq!(
            HeldSessions::load(bad).refusal(&request(Some("other"), false)),
            None
        );
    }
}
