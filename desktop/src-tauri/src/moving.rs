//! The Workspace file of a move onto a Team server (docs/specs/team-move.md, Contract C):
//! making it, and making it again at the handover when the Local Workspace has changed since,
//! so what arrives is what the Member has now. The list of pending moves is `workspaces`'s;
//! making a file takes a while, so the list is not held meanwhile. No Tauri types.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use crate::transfer::MAX_MOVE_BYTES;
use crate::workspaces::{Handover, Registry};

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

/// Makes the Workspace file of the Local Workspace `id` with `export` (its database, and where
/// the file goes). Nothing is left behind when that fails.
pub fn make(
    registry: &Mutex<Registry>,
    id: &str,
    export: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<Made, String> {
    let (db, (file, path)) = {
        let registry = registry.lock().unwrap();
        (registry.db_path(id), registry.new_move_file()?)
    };
    // Before the export: a change made during it counts as one made after it.
    let state = state_of(&db);
    let made = export(&db, &path).and_then(|()| {
        let size = fs::metadata(&path).map(|m| m.len());
        match size.map_err(|_| "The workspace could not be copied for the move.".to_owned())? {
            size if size > MAX_MOVE_BYTES => Err(format!(
                "This workspace is too large to move in one file (at most {} MB).",
                MAX_MOVE_BYTES / (1024 * 1024)
            )),
            _ => Ok(()),
        }
    });
    if let Err(message) = made {
        let _ = fs::remove_file(&path);
        return Err(message);
    }
    Ok(Made { file, state })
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
        let made = make(registry, &old.id, export)?;
        registry.lock().unwrap().replace_move_file(&old, &made)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::{Entry, Kind, MOVE_KEEPS_MS};

    const SERVER: &str = "https://infall.example.org";
    const T0: i64 = 1_800_000_000_000;

    struct Moving {
        _tmp: tempfile::TempDir,
        config: PathBuf,
        data: PathBuf,
        registry: Mutex<Registry>,
        local: Entry,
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
            let tmp = tempfile::tempdir().unwrap();
            let (config, data) = (tmp.path().join("config"), tmp.path().join("data"));
            let registry = Registry::new(config.clone(), data.clone());
            let local = registry.create_local("blank", Some("Thesis")).unwrap();
            registry.remember_team(SERVER).unwrap();
            let m = Moving {
                _tmp: tmp,
                config,
                data,
                registry: Mutex::new(registry),
                local,
            };
            m.write("first");
            let made = make(&m.registry, &m.local.id, copy).unwrap();
            let r = m.registry.lock().unwrap();
            r.add_pending_move(&m.local.id, SERVER, &made.file, T0, made.state)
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
