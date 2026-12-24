//! One copy of the app at a time on a data folder (docs/specs/desktop.md, "One copy of the
//! app at a time").
//!
//! Each running copy's server keeps the open Workspace in memory and saves what it holds, so
//! two copies on the same files would silently delete each other's Changes; and what a start
//! sweeps away may be what the other copy is using. So a copy first takes an exclusive lock
//! on a file in the data folder, and touches nothing without it.
//!
//! The lock is the operating system's (`flock`; `LockFileEx` on Windows), on the open file:
//! it goes when the process ends, however it ends. That the file exists means nothing, and it
//! is never deleted: a copy that found it gone would make another one, and lock that. Files
//! opened by the standard library are not handed on to child processes, so neither a Run nor
//! `claude` can keep the lock after the app. No Tauri types.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// The file that is locked, in the data folder.
const FILE: &str = "in-use.lock";
/// How often a copy that waits looks again.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// The data folder is this copy's for as long as this lives.
#[derive(Debug)]
pub struct FolderLock {
    _file: File,
}

/// Why the data folder is not this copy's.
#[derive(Debug)]
pub enum NotTaken {
    /// Another copy of the app has it.
    InUse,
    /// The lock could not be made at all, so nobody knows whether another copy has it.
    Failed(io::Error),
}

impl FolderLock {
    /// Takes `folder` (made if it is missing), trying for at most `wait`: another copy may
    /// be just ending, and an error may be a passing one (on Windows, a virus scanner that
    /// has the file open).
    pub fn take(folder: &Path, wait: Duration) -> Result<Self, NotTaken> {
        let deadline = Instant::now() + wait;
        loop {
            match Self::try_take(folder) {
                Err(_) if Instant::now() < deadline => thread::sleep(LOOK_EVERY),
                result => return result,
            }
        }
    }

    fn try_take(folder: &Path) -> Result<Self, NotTaken> {
        fs::create_dir_all(folder).map_err(NotTaken::Failed)?;
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            // Whoever can open the file can lock it: nobody else on this computer.
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(folder.join(FILE)).map_err(NotTaken::Failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(NotTaken::InUse),
            Err(TryLockError::Error(error)) => Err(NotTaken::Failed(error)),
        }
    }
}

/// Starts the app on `folder`: `start` is given the lock, so nothing it does can come before
/// the folder is this copy's. When it is not, only `refuse` runs.
pub fn start_alone<T>(
    folder: &Path,
    wait: Duration,
    start: impl FnOnce(FolderLock) -> T,
    refuse: impl FnOnce(NotTaken) -> T,
) -> T {
    match FolderLock::take(folder, wait) {
        Ok(lock) => start(lock),
        Err(not_taken) => refuse(not_taken),
    }
}

impl NotTaken {
    /// What the person is told before this copy quits: the title and the text.
    pub fn message(&self, folder: &Path) -> (&'static str, String) {
        match self {
            Self::InUse => (
                "Infall is already open",
                "Infall is already open on this computer. Use the window that is open.".to_owned(),
            ),
            Self::Failed(error) => (
                "Infall could not start",
                format!(
                    "Infall could not make sure that it is not already open on this computer, and \
                     two copies open at once could lose your work. Nothing was changed. Check that \
                     you can write to the folder {} and that it is on this computer's own disk, \
                     then open Infall again. ({error})",
                    folder.display()
                ),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::process::{Child, Command, Stdio};

    /// Long enough for anything that is going to happen; only a failing test waits it out.
    const LONG: Duration = Duration::from_secs(20);
    /// For a lock that is held and stays held.
    const SHORT: Duration = Duration::from_millis(200);

    /// This test program again, as another process that runs only the test `name` (one of the
    /// two at the end, which do nothing in an ordinary run) with `folder` to work on.
    fn other_process(name: &str, folder: &Path) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("folder_lock::tests::{name}")])
            .arg("--nocapture")
            .env("INFALL_TEST_LOCK_FOLDER", folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn folder_for_other_process() -> Option<std::path::PathBuf> {
        std::env::var_os("INFALL_TEST_LOCK_FOLDER").map(Into::into)
    }

    /// Waits until the other process has printed `word`.
    fn said(child: &mut Child, word: &str) {
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let found = lines.map_while(Result::ok).any(|l| l.contains(word));
        assert!(found, "the other process never said {word:?}");
    }

    #[test]
    fn a_second_holder_is_refused_and_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let _first = FolderLock::take(tmp.path(), LONG).unwrap();
        fs::write(tmp.path().join("workspaces.json"), "{}").unwrap();
        let second = FolderLock::take(tmp.path(), SHORT);
        assert!(matches!(second, Err(NotTaken::InUse)), "{second:?}");
        let mut names: Vec<_> = fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [FILE, "workspaces.json"]);
    }

    #[test]
    fn nothing_starts_before_the_folder_is_this_copys() {
        let tmp = tempfile::tempdir().unwrap();
        // While `start` runs, the folder is held already; and for as long as it keeps the lock.
        let lock = start_alone(
            tmp.path(),
            LONG,
            |lock| {
                let second = FolderLock::take(tmp.path(), Duration::ZERO);
                assert!(matches!(second, Err(NotTaken::InUse)), "{second:?}");
                lock
            },
            |refused| panic!("{refused:?}"),
        );
        // A second copy does not start at all.
        let refused = start_alone(
            tmp.path(),
            SHORT,
            |_| panic!("started without the folder"),
            |refused| refused,
        );
        assert!(matches!(refused, NotTaken::InUse), "{refused:?}");
        drop(lock);
        // Nor does one that cannot make the lock.
        let file = tmp.path().join("a file");
        fs::write(&file, "").unwrap();
        let refused = start_alone(
            &file,
            SHORT,
            |_| panic!("started without a lock"),
            |refused| refused,
        );
        assert!(matches!(refused, NotTaken::Failed(_)), "{refused:?}");
    }

    #[test]
    fn a_refusal_comes_after_the_wait_and_not_much_later() {
        let tmp = tempfile::tempdir().unwrap();
        let _first = FolderLock::take(tmp.path(), LONG).unwrap();
        let began = Instant::now();
        assert!(FolderLock::take(tmp.path(), SHORT).is_err());
        let took = began.elapsed();
        assert!(took >= SHORT && took < LONG / 2, "{took:?}");
    }

    #[test]
    fn it_is_free_again_once_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        drop(FolderLock::take(tmp.path(), LONG).unwrap());
        // Waits: a child another test is just starting may hold a copy for an instant.
        FolderLock::take(tmp.path(), LONG).unwrap();
    }

    #[test]
    fn it_waits_for_a_copy_that_is_ending() {
        let tmp = tempfile::tempdir().unwrap();
        let first = FolderLock::take(tmp.path(), LONG).unwrap();
        let began = Instant::now();
        let ending = thread::spawn(move || {
            thread::sleep(SHORT);
            drop(first);
        });
        FolderLock::take(tmp.path(), LONG).unwrap();
        assert!(began.elapsed() >= SHORT);
        ending.join().unwrap();
    }

    #[test]
    fn a_file_nobody_holds_is_no_obstacle() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(FILE), "left behind").unwrap();
        FolderLock::take(tmp.path(), SHORT).unwrap();
    }

    #[test]
    fn a_missing_folder_is_made() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("share").join("app.infall.desktop");
        let _lock = FolderLock::take(&folder, SHORT).unwrap();
        assert!(folder.join(FILE).is_file());
    }

    #[test]
    fn two_folders_are_two_locks() {
        let tmp = tempfile::tempdir().unwrap();
        let _a = FolderLock::take(&tmp.path().join("a"), SHORT).unwrap();
        let _b = FolderLock::take(&tmp.path().join("b"), SHORT).unwrap();
    }

    #[test]
    fn a_lock_that_cannot_be_made_is_not_one_that_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        // Where the folder should be is a file.
        let folder = tmp.path().join("a file");
        fs::write(&folder, "").unwrap();
        let failed = FolderLock::take(&folder, SHORT);
        assert!(matches!(failed, Err(NotTaken::Failed(_))), "{failed:?}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_open_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let _lock = FolderLock::take(tmp.path(), SHORT).unwrap();
        let mode = fs::metadata(tmp.path().join(FILE)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    #[test]
    fn another_process_is_refused_and_a_killed_one_lets_go() {
        let tmp = tempfile::tempdir().unwrap();
        let mut holder = other_process("holds_the_folder_when_asked", tmp.path());
        said(&mut holder, "held");
        let while_held = FolderLock::take(tmp.path(), SHORT);
        // Killed, not asked: as in a crash, nothing of its own runs any more.
        holder.kill().unwrap();
        holder.wait().unwrap();
        assert!(matches!(while_held, Err(NotTaken::InUse)), "{while_held:?}");
        FolderLock::take(tmp.path(), LONG).unwrap();
    }

    #[test]
    fn a_child_that_outlives_the_holder_does_not_keep_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let lock = FolderLock::take(tmp.path(), LONG).unwrap();
        let mut child = other_process("lingers_when_asked", tmp.path());
        said(&mut child, "lingering");
        drop(lock);
        let again = FolderLock::take(tmp.path(), LONG / 4);
        let alive = child.try_wait().unwrap().is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(alive, "the child ended by itself: nothing was shown");
        again.unwrap();
    }

    #[test]
    fn the_messages_say_what_to_do() {
        let folder = Path::new("/data/app.infall.desktop");
        let (title, text) = NotTaken::InUse.message(folder);
        assert_eq!(title, "Infall is already open");
        assert_eq!(
            text,
            "Infall is already open on this computer. Use the window that is open."
        );
        let error = io::Error::other("locks are not supported");
        let (title, text) = NotTaken::Failed(error).message(folder);
        assert_eq!(title, "Infall could not start");
        assert_eq!(
            text,
            "Infall could not make sure that it is not already open on this computer, and two \
             copies open at once could lose your work. Nothing was changed. Check that you can \
             write to the folder /data/app.infall.desktop and that it is on this computer's own \
             disk, then open Infall again. (locks are not supported)"
        );
    }

    // ---- what the other processes do -----------------------------------------------------

    #[test]
    fn holds_the_folder_when_asked() {
        let Some(folder) = folder_for_other_process() else {
            return;
        };
        let _lock = FolderLock::take(&folder, SHORT).unwrap();
        println!("held");
        thread::sleep(LONG);
    }

    #[test]
    fn lingers_when_asked() {
        if folder_for_other_process().is_some() {
            println!("lingering");
            thread::sleep(LONG);
        }
    }
}
