//! The Workspace file of a move onto a Team server (docs/specs/team-move.md, Contract C):
//! making it, and making it again at the handover when the Local Workspace has changed since,
//! so what arrives is what the Member has now. The list of pending moves is `workspaces`'s;
//! making a file takes a while, so the list is not held meanwhile. No Tauri types.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use infall_claude_driver::Secret;

use crate::sending::{Answer, Limits, NoAnswer, Parcel, Progress, Sender, Sending};
use crate::transfer;
use crate::workspaces::{Handover, PendingMove, Registry};

/// A Workspace file made for a move, not yet named by one.
pub struct Made {
    /// Its name in [`Registry::moves_dir`].
    pub file: String,
    /// What the Workspace's database was like when it was made ([`state_of`]).
    pub state: Option<String>,
}

/// What tells whether a database has changed: the size and the time of the last change of its
/// file, and of the log beside it that SQLite writes first. `None` when that cannot be told,
/// which counts as changed.
pub fn state_of(db: &Path) -> Option<String> {
    let of = |path: &Path| {
        let meta = fs::metadata(path).ok()?;
        let changed = match meta.modified().ok()?.duration_since(UNIX_EPOCH) {
            Ok(after) => after.as_nanos() as i128,
            Err(before) => -(before.duration().as_nanos() as i128),
        };
        Some((meta.len(), changed))
    };
    let (size, changed) = of(db)?;
    let mut log = db.as_os_str().to_owned();
    log.push("-wal");
    // An empty log says no more than none.
    let log = match of(Path::new(&log)) {
        Some((size, changed)) if size > 0 => format!("{size}@{changed}"),
        _ => "none".to_owned(),
    };
    Some(format!("{size}@{changed} {log}"))
}

/// Making the file needs room for this many copies of the Workspace for certain: the export
/// cleans one beside the database, then writes the file.
const COPIES: u64 = 2;
/// And for this many while SQLite rebuilds the first, unless its temporary files are on
/// another disk.
const COPIES_AT_MOST: u64 = 3;

/// Makes the Workspace file of the Local Workspace `id` with `export` (its database, and where
/// the file goes). `takes` says whether where it goes takes a file of that size; asked before
/// anything is copied, and again when the size is known exactly. Nothing is left behind when
/// that fails.
pub fn make(
    registry: &Mutex<Registry>,
    id: &str,
    takes: impl Fn(u64) -> Result<(), String>,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Made, String> {
    let (db, (file, path)) = {
        let registry = registry.lock().unwrap();
        (registry.db_path(id), registry.new_move_file()?)
    };
    // Before the export: a change made during it counts as one made after it.
    let state = state_of(&db);
    let size = holds(&db);
    let on_disk = |free: fn(&Path) -> Option<u64>| path.parent().and_then(free);
    takes(size)?;
    // Refused only when it surely cannot fit: with all that the system could make room for.
    room(size, COPIES, on_disk(infall_proc::free_space_at_most))?;
    let made = match export(&db, &path) {
        Ok(()) => match fs::metadata(&path) {
            Ok(file) => takes(file.len()),
            Err(_) => Err("The workspace could not be copied for the move.".to_owned()),
        },
        // Too little room is worth saying, if that may have been it: with what is free now.
        Err(message) => Err(
            match room(size, COPIES_AT_MOST, on_disk(infall_proc::free_space)) {
                Err(too_little) => too_little,
                Ok(()) => message,
            },
        ),
    };
    if let Err(message) = made {
        let _ = fs::remove_file(&path);
        return Err(message);
    }
    Ok(Made { file, state })
}

/// How much a copy of the SQLite database at `db` will be, about: the pages in use, by its
/// first page, without those that what was deleted left free. The file's size when that page
/// does not say.
fn holds(db: &Path) -> u64 {
    let size = fs::metadata(db).map_or(0, |m| m.len());
    let used = || {
        let mut head = [0u8; 100];
        fs::File::open(db).ok()?.read_exact(&mut head).ok()?;
        let number = |at: usize| {
            let bytes = head[at..at + 4].try_into().expect("four bytes");
            u64::from(u32::from_be_bytes(bytes))
        };
        // The number of pages is kept only by a version of SQLite that also writes 92.
        let known = head.starts_with(b"SQLite format 3\0") && number(24) == number(92);
        let page = match u16::from_be_bytes([head[16], head[17]]) {
            1 => 65_536,
            page => u64::from(page),
        };
        let (pages, free) = (number(28), number(36));
        (known && pages > free).then(|| (pages - free) * page)
    };
    used().unwrap_or(size)
}

/// Refuses when `free` bytes are less than `copies` of `size` take; not when it is not known.
fn room(size: u64, copies: u64, free: Option<u64>) -> Result<(), String> {
    let needed = size.saturating_mul(copies);
    match free {
        Some(free) if free < needed => Err(format!(
            "There is not enough room on this computer to copy this workspace for the move: \
             that takes {}, and {} are free.",
            transfer::said(needed),
            transfer::said_free(free)
        )),
        _ => Ok(()),
    }
}

/// A page that asks twice gets one file, not two made at the same time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// What `moveHandover` answers for the page of `origin`: the Workspace being moved there and
/// the size of its file, which is made again first when the Workspace has changed since.
/// `None` when nothing is being moved there. When the file cannot be made, the move stays.
///
/// A move that was sent and not answered for is told as it is: a server that may have the
/// Workspace needs its name, not its file, which is made again only if asked for ([`give`]).
pub fn hand_over(
    registry: &Mutex<Registry>,
    origin: &str,
    now: i64,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Option<Handover>, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let pending = registry.lock().unwrap().pending_move(origin, now)?;
    if pending.is_some_and(|pending| !pending.sent) {
        renew(registry, origin, now, export)?;
    }
    // Cancelled meanwhile: nothing is being moved there any more.
    registry.lock().unwrap().handover(origin, now)
}

/// The path of the file the page of `origin` takes (`moveFile`), from its beginning (`first`)
/// or further on. `None` when nothing is being moved there. The file is made again first when
/// the Workspace looks changed since it was made. (It may only look so: SQLite's log goes when
/// the last connection to the database closes, a backup's too. So the page is never refused
/// for it.)
pub fn give(
    registry: &Mutex<Registry>,
    origin: &str,
    now: i64,
    first: bool,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Option<PathBuf>, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    if first {
        renew(registry, origin, now, export)?;
    }
    registry.lock().unwrap().give_move_file(origin, now, first)
}

/// The file of a move that the app sends itself (`sendMove`).
pub struct ToSend {
    /// The move, as it was before this sending: whether an earlier file of it was sent and
    /// never answered for is not changed by what becomes of this one.
    pub pending: PendingMove,
    pub file: fs::File,
    pub size: u64,
}

/// The file to send to `origin`, open, made again first as for the page ([`give`]); `None`
/// when nothing is being moved there. It does not count as sent yet: that is when its first
/// byte goes ([`Registry::note_sent`]).
pub fn to_send(
    registry: &Mutex<Registry>,
    origin: &str,
    now: i64,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Option<ToSend>, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    renew(registry, origin, now, export)?;
    let registry = registry.lock().unwrap();
    let Some(pending) = registry.pending_move(origin, now)? else {
        return Ok(None);
    };
    let open = || {
        let file = fs::File::open(registry.move_file_path(&pending))?;
        let size = file.metadata()?.len();
        Ok::<_, std::io::Error>((file, size))
    };
    let (file, size) = open().map_err(|_| transfer::NOT_READ.to_owned())?;
    Ok(Some(ToSend {
        pending,
        file,
        size,
    }))
}

/// What `sendMove` does: has the app send the file of the move to `errand.origin` itself
/// (`sending`), and keeps what becomes known of it with the move, also when the page that asked
/// is gone by then.
pub fn send(
    registry: &Arc<Mutex<Registry>>,
    sending: &Arc<Sending>,
    errand: Errand,
    limits: &Limits,
    now: i64,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Answer, NoAnswer> {
    let Errand {
        origin,
        ticket,
        progress,
    } = errand;
    let file = to_send(registry, &origin, now, export)
        .and_then(|file| file.ok_or_else(|| NOTHING_TO_HAND_OVER.to_owned()))
        .map_err(NoAnswer::not_sent)?;
    let registry = registry.clone();
    let parcel = Parcel {
        file: file.file,
        size: file.size,
        origin,
        ticket,
        note: Box::new(move |news| registry.lock().unwrap().news(&file.pending, news)),
        progress,
    };
    sending.send(parcel, limits)
}

/// What the page asks for with `sendMove`.
pub struct Errand {
    /// The page's own origin.
    pub origin: String,
    pub ticket: Secret,
    pub progress: Progress,
}

pub const NOTHING_TO_HAND_OVER: &str = "There is no workspace from this computer to bring in.";

/// What `moveDone` does ([`Registry::move_done`]). A file still on its way is stopped: what
/// the page knows now is not to be changed by it. One that has gone whole is waited for,
/// unless the move ends here.
pub fn done(
    registry: &Mutex<Registry>,
    sender: &Sender,
    origin: &str,
    ok: bool,
    cancel: bool,
    now: i64,
) -> Result<bool, String> {
    match ok || cancel {
        true => sender.forget(origin),
        false => {
            sender.stop(None);
        }
    }
    registry.lock().unwrap().move_done(origin, ok, cancel, now)
}

/// The person cancels the move of the Local Workspace `id`: its file is not waited for any
/// more. The server may bring it in all the same, if it has it; the copy here is the person's
/// to change from now on.
pub fn cancel(registry: &Mutex<Registry>, sender: &Sender, id: &str) -> Result<(), String> {
    forget(registry, sender, id)?;
    registry.lock().unwrap().cancel_move_of(id)
}

/// The move of the Local Workspace `id`, if there is one, is about to go.
pub fn forget(registry: &Mutex<Registry>, sender: &Sender, id: &str) -> Result<(), String> {
    let to = registry.lock().unwrap().move_waiting(id)?;
    if let Some(to) = to {
        sender.forget(&to);
    }
    Ok(())
}

/// Makes the file of the pending move to `origin` again, when there is one and its file is not
/// the Workspace as it is now.
fn renew(
    registry: &Mutex<Registry>,
    origin: &str,
    now: i64,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let old = {
        let registry = registry.lock().unwrap();
        let pending = registry.pending_move(origin, now)?;
        pending.filter(|pending| !registry.up_to_date(pending))
    };
    if let Some(old) = old {
        let made = make(registry, &old.id, |_| Ok(()), export)?;
        registry.lock().unwrap().replace_move_file(&old, &made)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sending::News;
    use crate::sending::tests::{Conn, LIMITS, TICKET, serve_each};
    use crate::transfer::MAX_MOVE_BYTES;
    use crate::workspaces::{Entry, Kind, MOVE_KEEPS_MS};

    const SERVER: &str = "https://infall.example.org";
    const T0: i64 = 1_800_000_000_000;

    struct Moving {
        _tmp: tempfile::TempDir,
        config: PathBuf,
        data: PathBuf,
        registry: Arc<Mutex<Registry>>,
        local: Entry,
        server: String,
    }

    /// Stands in for the export: the file says what the database said.
    fn copy(db: &Path, dest: &Path) -> Result<(), String> {
        fs::copy(db, dest)
            .map(|_| ())
            .map_err(|_| "Not copied.".to_owned())
    }

    fn never(_: &Path, _: &Path) -> Result<(), String> {
        panic!("the file is not made again")
    }

    impl Moving {
        /// A Local Workspace whose move to [`SERVER`] is waiting.
        fn new() -> Moving {
            Moving::to(SERVER)
        }

        fn to(server: &str) -> Moving {
            let tmp = tempfile::tempdir().unwrap();
            let (config, data) = (tmp.path().join("config"), tmp.path().join("data"));
            let registry = Registry::new(config.clone(), data.clone());
            let local = registry.create_local("blank", Some("Thesis")).unwrap();
            registry.remember_team(server).unwrap();
            let m = Moving {
                _tmp: tmp,
                config,
                data,
                registry: Arc::new(Mutex::new(registry)),
                local,
                server: server.to_owned(),
            };
            m.write("first");
            let made = make(&m.registry, &m.local.id, |_| Ok(()), copy).unwrap();
            let r = m.registry.lock().unwrap();
            r.add_pending_move(&m.local.id, server, &made.file, T0, made.state)
                .unwrap();
            drop(r);
            m
        }

        fn write(&self, text: &str) {
            let db = self.registry.lock().unwrap().db_path(&self.local.id);
            fs::write(db, text).unwrap();
        }

        fn write_log(&self, text: &str) {
            let db = self.registry.lock().unwrap().db_path(&self.local.id);
            fs::write(db.with_file_name("workspace.sqlite-wal"), text).unwrap();
        }

        fn hand_over(
            &self,
            export: impl FnOnce(&Path, &Path) -> Result<(), String>,
        ) -> Result<Option<u64>, String> {
            Ok(hand_over(&self.registry, SERVER, T0, export)?.map(|h| {
                assert_eq!(h.name, "Thesis");
                h.size
            }))
        }

        /// What the page gets when it asks for the file.
        fn file(&self) -> Result<String, String> {
            self.file_by(copy)
        }

        fn file_by(
            &self,
            export: impl FnOnce(&Path, &Path) -> Result<(), String>,
        ) -> Result<String, String> {
            let path = give(&self.registry, SERVER, T0, true, export)?.expect("a move");
            Ok(fs::read_to_string(path).unwrap())
        }

        fn files(&self) -> usize {
            let dir = self.registry.lock().unwrap().moves_dir();
            fs::read_dir(dir).unwrap().count()
        }

        /// The list as another run of the app finds it.
        fn again(&self) -> Registry {
            Registry::new(self.config.clone(), self.data.clone())
        }

        fn unanswered(&self) -> bool {
            let r = self.again();
            r.not_sent(&self.local.id, None).is_err()
        }
    }

    #[test]
    fn an_unchanged_workspace_is_handed_over_as_it_was_written() {
        let m = Moving::new();
        assert_eq!(m.hand_over(never), Ok(Some(5)));
        assert_eq!(m.hand_over(never), Ok(Some(5)));
        assert_eq!(m.file().unwrap(), "first");
    }

    #[test]
    fn what_was_changed_while_the_move_waited_is_handed_over_too() {
        let m = Moving::new();
        m.write("first and second");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        assert_eq!(m.file().unwrap(), "first and second");
        assert_eq!(m.files(), 1, "the file from before is gone");
        // The server did not take it, so the Workspace here can be changed again.
        assert_eq!(m.again().move_done(SERVER, false, false, T0), Ok(true));
        // Made again once per change, also when the change is only in SQLite's log so far, and
        // when the size stays the same.
        assert_eq!(m.hand_over(never), Ok(Some(16)));
        m.write_log("a change");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        assert_eq!(m.hand_over(never), Ok(Some(16)));
        std::thread::sleep(std::time::Duration::from_millis(20));
        m.write("FIRST AND SECOND");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        assert_eq!(m.file().unwrap(), "FIRST AND SECOND");
        // Its week still counts from when the move was asked for.
        let r = m.again();
        assert_eq!(r.pending_move(SERVER, T0).unwrap().unwrap().at, T0);
    }

    #[test]
    fn a_move_from_an_earlier_version_is_written_again() {
        let m = Moving::new();
        let list = m.config.join("workspaces.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        let pending = json["pendingMoves"][0].as_object_mut().unwrap();
        pending.retain(|key, _| ["id", "origin", "file", "at"].contains(&key.as_str()));
        fs::write(&list, json.to_string()).unwrap();
        m.write("first and second");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
    }

    #[test]
    fn a_handover_that_cannot_be_made_is_said_and_the_move_stays() {
        let m = Moving::new();
        m.write("first and second");
        let full = |_: &Path, dest: &Path| {
            fs::write(dest, "half").unwrap();
            Err("There is no room.".to_owned())
        };
        assert_eq!(m.hand_over(full), Err("There is no room.".to_owned()));
        assert_eq!(m.files(), 1, "nothing half made is left");
        // The page is not given the file from before either.
        assert_eq!(m.file_by(full), Err("There is no room.".to_owned()));
        assert!(!m.unanswered());
        // Another try, once there is room.
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        assert_eq!(m.file().unwrap(), "first and second");
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_nothing_to_hand_over() {
        let m = Moving::new();
        let list = m.config.join("workspaces.json");
        fs::remove_file(&list).unwrap();
        fs::create_dir(&list).unwrap();
        assert!(m.hand_over(never).is_err());
    }

    #[test]
    fn a_move_cancelled_while_its_file_is_made_is_not_handed_over() {
        let m = Moving::new();
        m.write("first and second");
        let cancelled = |db: &Path, dest: &Path| {
            let r = m.registry.lock().unwrap();
            r.cancel_move_of(&m.local.id).unwrap();
            copy(db, dest)
        };
        assert_eq!(m.hand_over(cancelled), Ok(None));
        assert_eq!(m.files(), 0);
    }

    #[test]
    fn once_the_page_has_the_file_the_copy_here_is_not_changed_until_it_answers() {
        let m = Moving::new();
        assert_eq!(m.hand_over(never), Ok(Some(5)));
        assert!(!m.unanswered(), "looked at, not taken");
        m.file().unwrap();
        // The app may end before the page answers: it is remembered.
        assert!(m.unanswered());
        let said = m.again().not_sent(&m.local.id, None).unwrap_err();
        assert!(said.contains("“Thesis”"), "{said}");
        assert!(said.contains("infall.example.org"), "{said}");
        // Other Workspaces are not held back by it.
        let r = m.again();
        let other = r.create_local("blank", None).unwrap();
        assert_eq!(r.not_sent(&other.id, None), Ok(()));
        // Nor is it dropped after its week, which would let go of it unnoticed.
        r.prune_moves(T0 + 2 * MOVE_KEEPS_MS);
        assert!(m.unanswered());
        // Nor replaced: by another move of it, or of another Workspace to that server.
        assert!(r.not_sent(&other.id, Some(SERVER)).is_err());
        for id in [&m.local.id, &other.id] {
            let (file, path) = r.new_move_file().unwrap();
            fs::write(path, "x").unwrap();
            assert!(r.add_pending_move(id, SERVER, &file, T0, None).is_err());
        }
        // Nor let go of by forgetting the Team Workspace.
        let team = r.remember_team(SERVER).unwrap();
        assert!(r.remove(&team.id).is_err());
        assert!(m.unanswered());

        // The server did not take it: it can be changed again, and the change goes along.
        assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
        assert!(!m.unanswered());
        m.write("first and second");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        m.file().unwrap();
        // The server has it.
        assert_eq!(m.again().move_done(SERVER, true, false, T0), Ok(true));
        assert!(!m.unanswered());
        assert!(m.again().get(&m.local.id).unwrap().read_only());
    }

    /// `sent` in the answer to `moveHandover`, asked by a page in another run of the app.
    fn told_sent(m: &Moving) -> Option<bool> {
        let registry = Mutex::new(m.again());
        let handover = hand_over(&registry, SERVER, T0, never).unwrap();
        handover.map(|h| h.sent)
    }

    #[test]
    fn a_page_is_told_that_an_earlier_one_took_the_file_and_never_answered() {
        let m = Moving::new();
        assert_eq!(told_sent(&m), Some(false));
        assert_eq!(told_sent(&m), Some(false), "asking alone sends nothing");
        m.file().unwrap();
        assert_eq!(told_sent(&m), Some(true));
        assert_eq!(told_sent(&m), Some(true), "until one answers");
    }

    #[test]
    fn a_sent_move_is_told_whatever_became_of_its_file() {
        let m = Moving::new();
        m.file().unwrap();
        let told = |size| {
            let name = "Thesis".to_owned();
            let sent = true;
            Ok(Some(Handover { name, size, sent }))
        };
        let ask = || hand_over(&m.registry, SERVER, T0, never);
        // Out of date: not made again for the answer, so that cannot fail either.
        m.write("first and second");
        assert_eq!(ask(), told(5));
        // Gone: the size is what the database's is; and with no database, none.
        fs::remove_dir_all(m.registry.lock().unwrap().moves_dir()).unwrap();
        assert_eq!(ask(), told(16));
        fs::remove_file(m.registry.lock().unwrap().db_path(&m.local.id)).unwrap();
        assert_eq!(ask(), told(0));
        // The page can still confirm it.
        assert_eq!(m.again().move_done(SERVER, true, false, T0), Ok(true));
        assert!(m.again().get(&m.local.id).unwrap().read_only());
    }

    #[test]
    fn a_sent_moves_file_is_made_again_when_the_page_asks_for_it() {
        let m = Moving::new();
        m.file().unwrap();
        m.write("first and second");
        let give = |first, export: fn(&Path, &Path) -> Result<(), String>| {
            let path = give(&m.registry, SERVER, T0, first, export)?.expect("a move");
            Ok::<_, String>(fs::read_to_string(path).unwrap())
        };
        // It cannot be: the page is told, and what is known of the move stays.
        let full = |_: &Path, _: &Path| Err("There is no room.".to_owned());
        assert_eq!(give(true, full), Err("There is no room.".to_owned()));
        assert_eq!(told_sent(&m), Some(true));
        assert_eq!(give(true, copy).unwrap(), "first and second");
        assert_eq!((told_sent(&m), m.files()), (Some(true), 1));
        // The pieces after the first are of that same file, and so is the next taking of it.
        assert_eq!(give(false, never).unwrap(), "first and second");
        assert_eq!(give(true, never).unwrap(), "first and second");
        // Also when the file was gone.
        fs::remove_dir_all(m.registry.lock().unwrap().moves_dir()).unwrap();
        assert_eq!(give(true, copy).unwrap(), "first and second");
    }

    #[test]
    fn a_later_page_finishes_a_sent_move_without_taking_the_file_again() {
        let m = Moving::new();
        m.file().unwrap();
        assert_eq!(told_sent(&m), Some(true));
        // `moveDone({ ok: true })` from a page that never asked for the file.
        assert_eq!(m.again().move_done(SERVER, true, false, T0), Ok(true));
        let local = m.again().get(&m.local.id).unwrap();
        assert_eq!(local.moved_to.as_deref(), Some(SERVER));
        assert!(local.read_only());
        assert_eq!((told_sent(&m), m.files()), (None, 0));
        assert_eq!(m.again().move_waiting(&m.local.id), Ok(None));
        assert!(!m.unanswered(), "its copy opens, read-only");
    }

    #[test]
    fn a_later_page_can_put_a_sent_move_back_to_waiting() {
        let m = Moving::new();
        m.file().unwrap();
        // `moveDone({ ok: false })` from a page that never asked for the file.
        assert_eq!(m.again().move_done(SERVER, false, false, T0), Ok(true));
        assert_eq!(told_sent(&m), Some(false));
        let r = m.again();
        assert_eq!(
            r.move_waiting(&m.local.id).unwrap().as_deref(),
            Some(SERVER)
        );
        // An ordinary waiting move: the Workspace opens, is not moved, what is changed in it
        // goes along, and the week counts again.
        assert!(!m.unanswered());
        assert!(!r.get(&m.local.id).unwrap().read_only());
        m.write("first and second");
        assert_eq!(m.hand_over(copy), Ok(Some(16)));
        assert_eq!(m.file().unwrap(), "first and second");
        assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
        r.prune_moves(T0 + MOVE_KEEPS_MS);
        assert_eq!(r.move_waiting(&m.local.id), Ok(None));
    }

    #[test]
    fn a_page_that_did_not_ask_again_does_not_get_an_old_file() {
        let m = Moving::new();
        assert_eq!(m.hand_over(never), Ok(Some(5)));
        m.write("first and second");
        assert_eq!(m.file().unwrap(), "first and second");
        assert!(m.unanswered());
    }

    /// SQLite's log goes when the last connection closes (a backup's, or the export's own):
    /// the database then looks changed although nothing in it is.
    #[test]
    fn a_log_that_goes_away_does_not_keep_the_file_from_the_page() {
        let m = Moving::new();
        let db = m.registry.lock().unwrap().db_path(&m.local.id);
        let log = db.with_file_name("workspace.sqlite-wal");
        m.write_log("a change");
        assert_eq!(m.hand_over(copy), Ok(Some(5)));
        // Between the page's two calls.
        fs::remove_file(&log).unwrap();
        assert_eq!(m.file().unwrap(), "first");
        // And by the export itself, both times the page asks.
        for _ in 0..2 {
            m.write_log("another");
            let closing = |db: &Path, dest: &Path| {
                copy(db, dest)?;
                fs::remove_file(&log).map_err(|e| e.to_string())
            };
            assert_eq!(m.file_by(closing).unwrap(), "first");
        }
        // The pieces after the first are of the same file.
        let path = give(&m.registry, SERVER, T0, false, never).unwrap();
        assert_eq!(fs::read_to_string(path.unwrap()).unwrap(), "first");
    }

    /// What is sent by the app itself, read to its end.
    fn to_send_now(m: &Moving, export: fn(&Path, &Path) -> Result<(), String>) -> (String, ToSend) {
        let mut parcel = to_send(&m.registry, SERVER, T0, export)
            .unwrap()
            .expect("a move");
        let mut text = String::new();
        parcel.file.read_to_string(&mut text).unwrap();
        (text, parcel)
    }

    #[test]
    fn a_file_the_app_sends_counts_as_sent_when_it_goes_and_not_before() {
        let m = Moving::new();
        m.write("first and second");
        // Made again first, as for the page.
        let (text, parcel) = to_send_now(&m, copy);
        assert_eq!((text.as_str(), parcel.size), ("first and second", 16));
        let pending = parcel.pending;
        assert_eq!(
            (pending.id.as_str(), pending.sent),
            (m.local.id.as_str(), false)
        );
        assert_eq!(m.files(), 1);
        assert!(!m.unanswered(), "nothing has gone");
        // The first byte.
        let note = |news| m.again().news(&pending, news);
        note(News::Going).unwrap();
        assert!(m.unanswered());
        assert_eq!(told_sent(&m), Some(true), "also to another run of the app");
        // It ended before the last one: an ordinary waiting move, whose Workspace opens.
        note(News::NotThere).unwrap();
        assert!(!m.unanswered());
        assert_eq!(told_sent(&m), Some(false));
        // Nothing for another server.
        let other = to_send(&m.registry, "https://other.example.org", T0, never);
        assert!(other.unwrap().is_none());
    }

    #[test]
    fn a_file_sent_again_is_told_whether_an_earlier_one_may_have_arrived() {
        let m = Moving::new();
        let (_, parcel) = to_send_now(&m, never);
        m.again().news(&parcel.pending, News::Going).unwrap();
        // The app ended there. Sending it once more and stopping says nothing about that one.
        let (_, parcel) = to_send_now(&m, never);
        assert!(parcel.pending.sent);
        m.again().news(&parcel.pending, News::Going).unwrap();
        m.again().news(&parcel.pending, News::NotThere).unwrap();
        assert!(m.unanswered());
    }

    #[test]
    fn a_move_that_is_gone_is_not_noted_as_sent() {
        let m = Moving::new();
        let (_, parcel) = to_send_now(&m, never);
        m.again().cancel_move_of(&m.local.id).unwrap();
        // So its first byte does not go.
        let pending = parcel.pending;
        for news in [News::Going, News::Whole] {
            assert!(m.again().news(&pending, news).is_err(), "{news:?}");
        }
        for news in [News::NotThere, News::NotEmpty, News::Arrived] {
            assert_eq!(m.again().news(&pending, news), Ok(()), "{news:?}");
        }
        assert!(!m.again().get(&m.local.id).unwrap().read_only());
        // Nor is another Workspace's move to that server taken for it.
        let r = m.again();
        let other = r.create_local("blank", None).unwrap();
        let (file, path) = r.new_move_file().unwrap();
        fs::write(path, "x").unwrap();
        r.add_pending_move(&other.id, SERVER, &file, T0, None)
            .unwrap();
        assert!(r.news(&pending, News::Going).is_err());
        assert_eq!(r.not_sent(&other.id, None), Ok(()));
        // Nor a later move of the same Workspace to it.
        r.cancel_move_of(&other.id).unwrap();
        let (file, path) = r.new_move_file().unwrap();
        fs::write(path, "x").unwrap();
        r.add_pending_move(&m.local.id, SERVER, &file, T0 + 1, None)
            .unwrap();
        assert!(r.news(&pending, News::Going).is_err());
        assert_eq!(r.news(&pending, News::Arrived), Ok(()));
        assert!(!r.get(&m.local.id).unwrap().read_only());
        assert!(!m.unanswered());
    }

    const BROUGHT_IN: &str = r#"{"members":[],"you_were":"Ada"}"#;

    /// Has the file sent, as `move_send` does.
    fn has_sent(m: &Moving, sender: &Sender, id: &str) -> Result<Answer, NoAnswer> {
        let sending = Sending::new(id.to_owned());
        let _slot = sender.begin(&m.server, &sending)?;
        let errand = Errand {
            origin: m.server.clone(),
            ticket: Secret::new(TICKET),
            progress: Box::new(|_, _| {}),
        };
        send(&m.registry, &sending, errand, &LIMITS, T0, copy)
    }

    /// `moveDone` from the page of the server.
    fn says(m: &Moving, sender: &Sender, ok: bool) -> Result<bool, String> {
        done(&m.registry, sender, &m.server, ok, false, T0)
    }

    type Handle = Box<dyn FnOnce(Conn) + Send>;

    /// Takes the whole file, then answers so.
    fn answers(status: &'static str, body: &'static str) -> Handle {
        Box::new(move |mut conn| {
            conn.go_on();
            conn.take(5);
            conn.answer(status, body);
        })
    }

    /// Takes the whole file and hangs up.
    fn hangs_up() -> Handle {
        Box::new(|mut conn| {
            conn.go_on();
            conn.take(5);
        })
    }

    const REFUSED: &str = r#"{"error":{"code":"not_a_workspace_file","message":"No."}}"#;
    const NOT_EMPTY: &str = r#"{"error":{"code":"not_empty","message":"No."}}"#;

    #[test]
    fn a_page_that_tries_again_does_not_free_a_copy_whose_file_is_unanswered() {
        let (got_it, whole) = std::sync::mpsc::channel();
        let (go, answer) = std::sync::mpsc::channel::<()>();
        let (origin, server) = serve_each(vec![Box::new(move |mut conn| {
            conn.go_on();
            conn.take(5);
            got_it.send(()).unwrap();
            answer.recv().unwrap();
            conn.answer("200 OK", BROUGHT_IN);
        })]);
        let (m, sender) = (Moving::to(&origin), Sender::default());
        std::thread::scope(|scope| {
            let going = scope.spawn(|| has_sent(&m, &sender, "1"));
            whole.recv().unwrap();
            // The page is loaded again. The server says that it is empty: a proxy in front of it
            // still has the file. So the Admin tries again, and stops.
            sender.stop(None);
            let again = has_sent(&m, &sender, "2").unwrap_err();
            assert!(again.sent, "{}", again.message);
            assert!(!sender.stop(Some("2")));
            assert_eq!(says(&m, &sender, false), Ok(true));
            assert!(m.unanswered(), "the server may still bring it in");
            // And then it does, with nobody there to hear it but the app.
            go.send(()).unwrap();
            assert_eq!(going.join().unwrap().unwrap().status, 200);
        });
        server.join().unwrap();
        let local = m.again().get(&m.local.id).unwrap();
        assert_eq!(local.moved_to.as_deref(), Some(m.server.as_str()));
        assert_eq!((m.files(), m.unanswered()), (0, false));
        // A page that learns it too is not refused, however often it says so.
        for _ in 0..2 {
            assert_eq!(says(&m, &sender, true), Ok(true));
        }
        // What it cannot say any more is that it is not there.
        assert_eq!(says(&m, &sender, false), Ok(false));
        assert!(m.again().get(&m.local.id).unwrap().read_only());
        let other = done(&m.registry, &sender, SERVER, true, false, T0);
        assert_eq!(other, Ok(false), "to another server nothing was moved");
    }

    #[test]
    fn a_refusal_of_the_whole_file_makes_it_a_waiting_move_again() {
        let (origin, server) = serve_each(vec![
            answers("400 Bad Request", REFUSED),
            answers("409 Conflict", NOT_EMPTY),
        ]);
        let (m, sender) = (Moving::to(&origin), Sender::default());
        for status in [400, 409] {
            assert_eq!(has_sent(&m, &sender, "1").unwrap().status, status);
            // With nobody but the app to hear it: the copy opens, and is not moved.
            assert!(!m.unanswered(), "{status}");
            assert!(!m.again().get(&m.local.id).unwrap().read_only());
            let pending = m.again().pending_move(&origin, T0).unwrap().unwrap();
            assert_eq!((pending.sent, pending.whole), (false, false), "{status}");
        }
        server.join().unwrap();
    }

    #[test]
    fn a_later_answer_says_nothing_about_an_earlier_file() {
        let gateway: Handle = answers("504 Gateway Timeout", "");
        for unanswered in [hangs_up(), gateway] {
            let (origin, server) = serve_each(vec![
                unanswered,
                answers("400 Bad Request", REFUSED),
                // It has a Workspace: that may be this one.
                Box::new(|mut conn| conn.answer("409 Conflict", NOT_EMPTY)),
                answers("200 OK", BROUGHT_IN),
            ]);
            let (mut m, sender) = (Moving::to(&origin), Sender::default());
            let _ = has_sent(&m, &sender, "1");
            assert!(m.unanswered());
            // The page heard that the server is empty, and says that it did not arrive.
            assert_eq!(says(&m, &sender, false), Ok(true));
            assert!(m.unanswered());
            for status in [400, 409] {
                // Also in the next run of the app.
                m.registry = Arc::new(Mutex::new(m.again()));
                assert_eq!(has_sent(&m, &sender, "2").unwrap().status, status);
                assert_eq!(says(&m, &sender, false), Ok(true));
                assert!(m.unanswered(), "{status}");
            }
            assert_eq!(has_sent(&m, &sender, "3").unwrap().status, 200);
            assert!(m.again().get(&m.local.id).unwrap().read_only());
            server.join().unwrap();
        }
    }

    #[test]
    fn a_server_that_failed_after_the_whole_file_may_have_it() {
        const INTERNAL: &str = r#"{"error":{"code":"internal","message":"No."}}"#;
        let failed = answers("500 Internal Server Error", INTERNAL);
        let conflict: Handle = Box::new(|mut conn| conn.answer("409 Conflict", NOT_EMPTY));
        let (origin, server) = serve_each(vec![failed, conflict]);
        let (m, sender) = (Moving::to(&origin), Sender::default());
        for status in [500, 409] {
            assert_eq!(has_sent(&m, &sender, "1").unwrap().status, status);
            // The page shows a failure, and says so.
            assert_eq!(says(&m, &sender, false), Ok(true));
            assert!(m.unanswered(), "two copies would go different ways");
        }
        server.join().unwrap();
    }

    #[test]
    fn a_server_that_is_not_empty_may_have_what_an_earlier_page_took() {
        let conflict: Handle = Box::new(|mut conn| conn.answer("409 Conflict", NOT_EMPTY));
        let (origin, server) = serve_each(vec![conflict]);
        let (m, sender) = (Moving::to(&origin), Sender::default());
        // An earlier page took the file and never answered.
        give(&m.registry, &origin, T0, true, never).unwrap();
        assert_eq!(has_sent(&m, &sender, "1").unwrap().status, 409);
        assert_eq!(says(&m, &sender, false), Ok(true));
        assert!(m.unanswered());
        server.join().unwrap();
    }

    #[test]
    fn cancelling_a_move_ends_the_wait_and_the_next_one_is_its_own() {
        let (got_it, whole) = std::sync::mpsc::channel();
        let first: Handle = Box::new(move |mut conn| {
            conn.go_on();
            conn.take(5);
            got_it.send(()).unwrap();
            // Until the app hangs up; then it is brought in all the same.
            conn.take(1);
        });
        let (origin, server) = serve_each(vec![first, answers("400 Bad Request", REFUSED)]);
        let (m, sender) = (Moving::to(&origin), Sender::default());
        std::thread::scope(|scope| {
            let going = scope.spawn(|| has_sent(&m, &sender, "1"));
            whole.recv().unwrap();
            assert!(m.unanswered());
            cancel(&m.registry, &sender, &m.local.id).unwrap();
            assert!(going.join().unwrap().is_err());
        });
        // The person chose to go on here: the copy opens and can be changed.
        assert!(!m.unanswered());
        assert!(!m.again().get(&m.local.id).unwrap().read_only());
        assert_eq!(m.files(), 0);
        // Moved to the same server once more: at once, and with nothing left of the first.
        let made = make(&m.registry, &m.local.id, |_| Ok(()), copy).unwrap();
        m.again()
            .add_pending_move(&m.local.id, &origin, &made.file, T0 + 1, made.state)
            .unwrap();
        assert_eq!(has_sent(&m, &sender, "2").unwrap().status, 400);
        assert!(!m.unanswered());
        server.join().unwrap();
    }

    #[test]
    fn a_file_larger_than_a_page_can_take_is_made_and_only_the_page_is_refused_it() {
        let m = Moving::new();
        m.write("first and second");
        const LARGE: u64 = MAX_MOVE_BYTES + 1;
        let large = |_: &Path, dest: &Path| {
            let file = fs::File::create(dest).unwrap();
            file.set_len(LARGE).map_err(|e| e.to_string())
        };
        assert_eq!(m.hand_over(large), Ok(Some(LARGE)));
        let parcel = to_send(&m.registry, SERVER, T0, never).unwrap().unwrap();
        assert_eq!(parcel.size, LARGE);
        let path = give(&m.registry, SERVER, T0, true, never).unwrap().unwrap();
        assert_eq!(
            crate::transfer::read_chunk(&path, 0),
            Err("The file is too large to hand over (at most 512 MB).".to_owned())
        );
    }

    /// The first page of an SQLite database of `pages` pages of 4096 bytes, `unused` of them.
    fn header(pages: u32, unused: u32) -> Vec<u8> {
        let mut page = vec![0u8; 4096];
        page[..16].copy_from_slice(b"SQLite format 3\0");
        page[16..18].copy_from_slice(&4096u16.to_be_bytes());
        page[24..28].copy_from_slice(&7u32.to_be_bytes());
        page[28..32].copy_from_slice(&pages.to_be_bytes());
        page[36..40].copy_from_slice(&unused.to_be_bytes());
        page[92..96].copy_from_slice(&7u32.to_be_bytes());
        page
    }

    #[test]
    fn a_workspace_too_large_for_the_server_is_refused_before_it_is_copied() {
        let m = Moving::new();
        let db = m.registry.lock().unwrap().db_path(&m.local.id);
        let small = |bytes: u64| match bytes {
            0..=40_960 => Ok(()),
            _ => Err(format!("{bytes} is too large.")),
        };
        fs::write(&db, header(11, 0)).unwrap();
        assert_eq!(
            make(&m.registry, &m.local.id, small, never).err(),
            Some("45056 is too large.".to_owned())
        );
        assert_eq!(m.files(), 1, "only the file of the move that waits");
        // What was deleted from it is not copied, so it does not count.
        fs::write(&db, header(11, 1)).unwrap();
        make(&m.registry, &m.local.id, small, copy).unwrap();
        // What cannot be told before is looked at after, and then nothing is left.
        let more = |_: &Path, dest: &Path| fs::write(dest, vec![0; 50_000]).map_err(|_| "".into());
        let files = m.files();
        assert_eq!(
            make(&m.registry, &m.local.id, small, more).err(),
            Some("50000 is too large.".to_owned())
        );
        assert_eq!(m.files(), files);
    }

    #[test]
    fn what_a_database_holds_is_read_from_its_first_page() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("db");
        let of = |bytes: &[u8]| {
            fs::write(&db, bytes).unwrap();
            holds(&db)
        };
        assert_eq!(of(&header(100, 0)), 409_600);
        assert_eq!(of(&header(100, 30)), 286_720);
        // Pages of 64 KB are written as 1.
        let mut largest = header(100, 0);
        largest[16..18].copy_from_slice(&1u16.to_be_bytes());
        assert_eq!(of(&largest), 6_553_600);
        // Not to be believed, or not a database: the file's size.
        let mut stale = header(100, 0);
        stale[92..96].copy_from_slice(&6u32.to_be_bytes());
        assert_eq!(of(&stale), 4096);
        assert_eq!(of(&header(3, 4)), 4096);
        assert_eq!(of(b"first"), 5);
        assert_eq!(holds(tmp.path().join("missing").as_path()), 0);
    }

    #[test]
    fn a_workspace_that_does_not_fit_on_the_disk_twice_is_refused() {
        const GB: u64 = 1 << 30;
        // Not known is not refused.
        assert_eq!(room(GB, 2, None), Ok(()));
        assert_eq!(room(GB, 2, Some(2 * GB)), Ok(()));
        assert_eq!(room(u64::MAX, 2, Some(u64::MAX)), Ok(()));
        assert_eq!(
            room(GB, 2, Some(2 * GB - 1)).unwrap_err(),
            "There is not enough room on this computer to copy this workspace for the move: that \
             takes 2 GB, and 1.9 GB are free."
        );
    }

    /// Larger than the disk of any computer this runs on; only a hole.
    #[cfg(unix)]
    #[test]
    fn a_full_disk_is_said_before_anything_is_copied() {
        let m = Moving::new();
        let db = m.registry.lock().unwrap().db_path(&m.local.id);
        let file = fs::File::create(&db).unwrap();
        if file.set_len(15 << 40).is_err() {
            eprintln!("SKIPPED: this file system has no files that large");
            return;
        }
        let said = make(&m.registry, &m.local.id, |_| Ok(()), never)
            .err()
            .unwrap();
        assert!(said.contains("not enough room"), "{said}");
        assert_eq!(m.files(), 1);
    }

    #[test]
    fn a_workspace_is_opened_as_it_is_and_not_as_it_was_listed() {
        let m = Moving::new();
        let listed = m.again().get(&m.local.id).unwrap();
        assert_eq!(m.again().to_open(&listed.id).unwrap(), listed);
        m.file().unwrap();
        assert!(m.again().to_open(&listed.id).is_err());
        // Answered between the list being shown and the click: read-only from now on.
        assert_eq!(m.again().move_done(SERVER, true, false, T0), Ok(true));
        assert!(!listed.read_only());
        assert!(m.again().to_open(&listed.id).unwrap().read_only());
    }

    #[test]
    fn a_waiting_move_can_be_cancelled_on_the_start_screen() {
        let m = Moving::new();
        m.file().unwrap();
        let r = m.again();
        assert_eq!(
            r.move_waiting(&m.local.id).unwrap().as_deref(),
            Some(SERVER)
        );
        r.cancel_move_of(&m.local.id).unwrap();
        assert_eq!(r.move_waiting(&m.local.id), Ok(None));
        assert_eq!((m.files(), m.unanswered()), (0, false));
        let kept = r.get(&m.local.id).unwrap();
        assert_eq!((kept.kind, kept.read_only()), (Kind::Local, false));
        assert_eq!(m.hand_over(never), Ok(None));
        // Twice does nothing.
        r.cancel_move_of(&m.local.id).unwrap();
    }

    /// With the server's own export: it leaves the database as it was, so the file is not
    /// made again for nothing.
    #[test]
    fn exporting_a_workspace_does_not_count_as_changing_it() {
        use infall_server::local::{LocalOptions, Preset, export_for_move, start_local};
        let m = Moving::new();
        let db = m.registry.lock().unwrap().db_path(&m.local.id);
        fs::remove_file(&db).unwrap();
        let web = m.config.join("web");
        fs::create_dir_all(&web).unwrap();
        fs::write(web.join("index.html"), "<!doctype html>").unwrap();
        tauri::async_runtime::block_on(async {
            let server = start_local(LocalOptions {
                db: db.clone(),
                web_dir: web,
                preset: Preset::Tutorial,
                member_name: "Ada".to_owned(),
                port: None,
                read_only: false,
                moved_to: None,
            });
            server.await.unwrap().stop().await;
        });
        let export = |db: &Path, dest: &Path| export_for_move(db, dest).map_err(|e| e.to_string());
        assert!(m.hand_over(export).unwrap().is_some_and(|size| size > 5));
        assert!(m.hand_over(never).unwrap().is_some());
    }
}
