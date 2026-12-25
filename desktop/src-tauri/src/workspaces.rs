//! The Workspaces the app knows: every Local Workspace it made and every Team Workspace it
//! was signed in to, kept in `workspaces.json` in the app's config directory. Each Local
//! Workspace has a directory of its own in the app's data directory, holding its database
//! and the files the server keeps beside it. No Tauri types.
//!
//! Every change reads the file, changes it and writes it back whole (to a temporary file
//! first, then moved into place); the caller makes sure two changes do not overlap. A file
//! that cannot be read (held by another program, not allowed) is an error, and nothing is
//! written. A damaged one is copied aside (`workspaces.json.damaged`, never over an earlier
//! one) before it is written over: the entries that still make sense stay, and the Local
//! Workspaces whose folders are there are listed again ([`Registry::repair`]). That a Local
//! Workspace was moved to a Team server, or sent to one and not answered for, is noted in its
//! folder as well ([`MOVED_FILE`], [`SENT_FILE`]), and what either of the two says is believed.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::address::parse_server_address;
use crate::moving::{self, Made};
use crate::sending::News;

const FILE: &str = "workspaces.json";
/// What an earlier version of the app kept: one server address.
const OLD_FILE: &str = "config.json";
/// The id given to the Team Workspace made from an earlier version's address.
const MIGRATED_ID: &str = "earlier-server";
/// In the data directory: one directory per Local Workspace, named by its id.
const LOCAL_DIR: &str = "workspaces";
const DB_FILE: &str = "workspace.sqlite";
/// Beside the database of a Local Workspace that was moved: the Team server's origin. The list
/// says so too, but it can be lost, and the copy must not become writable then.
const MOVED_FILE: &str = "moved-to-team-server.txt";
/// The same for one whose move was sent and not answered for: it must not be changed until
/// that is known.
const SENT_FILE: &str = "sent-to-team-server.txt";
/// Where a copy was moved or sent to when one of these is there and does not say.
const SOME_SERVER: &str = "a Team server";
const MAX_NAME_CHARS: usize = 80;
/// A list that cannot be read (another program holds it for a moment) is tried this many
/// times, this far apart.
const READ_TRIES: u32 = 10;
const READ_AGAIN_EVERY: Duration = Duration::from_millis(50);
/// What a Local Workspace is called whose entry in the list was lost.
const RECOVERED_NAME: &str = "Recovered workspace";

/// The Presets a Local Workspace can be made from: id (Contract A) and the name a new
/// Workspace gets when none is given.
pub const PRESETS: [(&str, &str); 4] = [
    ("tutorial", "Tutorial"),
    ("blank", "Blank"),
    ("literature-review", "Literature review"),
    ("research-project", "Research project"),
];

fn preset_name(id: &str) -> Option<&'static str> {
    PRESETS
        .iter()
        .find(|(p, _)| *p == id)
        .map(|(_, name)| *name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Local,
    Team,
}

/// One Workspace, as the list keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Local: the Preset it was made from.
    pub preset: Option<String>,
    /// Team: the server origin.
    pub address: Option<String>,
    /// Unix milliseconds.
    pub last_opened: Option<i64>,
    /// Local: the port its server asks for at every start, so its address (and what the
    /// web UI keeps in the browser's storage for that address) stays the same. Not shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Local: when the newest backup in its folder was made (unix ms), as last seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_backup: Option<i64>,
    /// Local: the Team server's origin it was moved to (docs/specs/team-move.md, decision 3).
    /// Such a Workspace stays on this computer and opens read-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// Team: what the "server is outdated" message was last shown for (the server's version
    /// and the app's, `server_version::said_key`), so it is shown once per pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outdated_said: Option<String>,
}

/// A move of a Local Workspace onto a Team server that the server's page has not taken yet
/// (docs/specs/team-move.md, Contract C): the Workspace file written for it waits in the
/// app's data directory until the page of `origin` takes it (`moveFile`, `moveDone`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingMove {
    /// The Local Workspace's id.
    pub id: String,
    /// The Team server's origin, as `parse_server_address` returns it.
    pub origin: String,
    /// The file's name in [`Registry::moves_dir`]; never a path, so nothing written into
    /// the list by hand can point the bridge at another file.
    pub file: String,
    /// When the move was asked for (unix ms).
    pub at: i64,
    /// What the Workspace's database was like when the file was written (`moving::state_of`).
    /// Without one (an earlier version's), the file is written again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The server's page took the file and has not said what became of it: the server may
    /// have the Workspace, so the one here is not changed until that is known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
    /// The app itself sent the whole file, and was not told what became of it. Then a page that
    /// says "not there" does not make it so: something in between may still pass the file on.
    /// Ended by the server's answer to a later file, or by cancelling the move.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

/// What `moveHandover` tells the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handover {
    pub name: String,
    pub size: u64,
    /// Its file was already given to a page that has not said what became of it
    /// ([`PendingMove::sent`]): the server may have the Workspace.
    pub sent: bool,
}

/// A pending move is dropped, with its file, a week after it was made; not one whose file was
/// sent and not answered for.
pub const MOVE_KEEPS_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// In the data directory: the Workspace files of pending moves (owner-only).
const MOVES_DIR: &str = "moves";

/// One Workspace, as the start screen gets it (Contract C's `WorkspaceEntry`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub preset: Option<String>,
    pub address: Option<String>,
    pub last_opened: Option<i64>,
    /// Local only (docs/specs/portability.md, Contract C).
    pub last_backup: Option<i64>,
    /// Local only (docs/specs/team-move.md, Contract C).
    pub moved_to: Option<String>,
    /// Local only: the origin of the Team server a move of it is waiting for, if one is
    /// (`start_view` fills it in: the list keeps it with the move).
    pub move_waiting: Option<String>,
    /// Local only: that move was sent, and it is not known whether it arrived.
    pub move_sent: bool,
    /// Local only: the PDFs kept with it (docs/specs/pdf-sources.md, decision 6), when the
    /// server crate can say; `null` otherwise, and then Export… offers no choice about them.
    pub files: Option<FilesSummary>,
}

/// How many files (PDFs) a Local Workspace keeps beside its database, and their size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FilesSummary {
    pub count: u64,
    pub bytes: u64,
}

impl Entry {
    pub fn listed(&self) -> Listed {
        Listed {
            id: self.id.clone(),
            kind: self.kind,
            name: self.name.clone(),
            preset: self.preset.clone(),
            address: self.address.clone(),
            last_opened: self.last_opened,
            last_backup: self.last_backup,
            moved_to: self.moved_to.clone(),
            move_waiting: None,
            move_sent: false,
            files: None,
        }
    }

    /// A Team Workspace that was not opened yet, named after its host.
    fn team(origin: &str) -> Entry {
        Entry {
            id: new_id(),
            kind: Kind::Team,
            name: host_name(origin),
            preset: None,
            address: Some(origin.to_owned()),
            last_opened: None,
            port: None,
            last_backup: None,
            moved_to: None,
            outdated_said: None,
        }
    }

    fn is_team_at(&self, origin: &str) -> bool {
        self.kind == Kind::Team && self.address.as_deref() == Some(origin)
    }

    /// Whether its server is started read-only: a Local Workspace moved to a Team server.
    pub fn read_only(&self) -> bool {
        self.kind == Kind::Local && self.moved_to.is_some()
    }

    /// What Run approvals are remembered under: a Team Workspace's origin (as before
    /// Workspaces existed), a Local Workspace's id, whose address may change.
    pub fn approvals_key(&self) -> String {
        match (self.kind, &self.address) {
            (Kind::Team, Some(origin)) => origin.clone(),
            _ => format!("local:{}", self.id),
        }
    }

    /// How the approval window names the Workspace, under "From server": a Team
    /// Workspace's server, a Local Workspace's name.
    pub fn approvals_name(&self) -> String {
        match (self.kind, &self.address) {
            (Kind::Team, Some(origin)) => origin.clone(),
            _ => format!("{} (on this computer)", self.name),
        }
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    workspaces: Vec<Entry>,
    /// The Workspace to open as soon as the app starts, once: set just before the app
    /// restarts itself to open it.
    open_next: Option<String>,
    /// At most one per Team origin and one per Local Workspace.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending_moves: Vec<PendingMove>,
}

impl Stored {
    /// Drops the pending moves that no longer make sense: whose Local Workspace is gone or
    /// already moved, whose Team Workspace was forgotten, and (with `now`) those older than
    /// [`MOVE_KEEPS_MS`]. Returns the files of those dropped, to delete once saved.
    fn drop_stale_moves(&mut self, now: Option<i64>) -> Vec<String> {
        let workspaces = &self.workspaces;
        let mut dropped = Vec::new();
        self.pending_moves.retain(|m| {
            let (local, team) = (move_from(workspaces, m), move_to(workspaces, m));
            let young = |now: i64| now.saturating_sub(m.at) < MOVE_KEEPS_MS;
            let fresh = m.sent || now.is_none_or(young);
            let keep = local && team && fresh;
            if !keep {
                dropped.push(m.file.clone());
            }
            keep
        });
        dropped
    }
}

impl Stored {
    /// The Local Workspace `id` was sent to the server at `to`, by its own folder's word.
    /// Whether that was new to the list.
    fn add_sent(&mut self, id: &str, to: String) -> bool {
        let mut moves = self.pending_moves.iter_mut();
        let here = moves.find(|m| m.id == id && (m.origin == to || to == SOME_SERVER));
        if let Some(m) = here {
            let new = !m.sent;
            (m.sent, m.whole) = (true, m.whole || new);
            return new;
        }
        // One move for each Workspace and each server. Files of those that go are swept.
        self.pending_moves
            .retain(|m| m.id != id && (m.sent || m.origin != to));
        if to != SOME_SERVER && !self.workspaces.iter().any(|e| e.is_team_at(&to)) {
            self.workspaces.push(Entry::team(&to));
        }
        self.pending_moves.push(PendingMove {
            id: id.to_owned(),
            origin: to,
            // Not there: made when it is asked for.
            file: new_move_name(),
            at: 0,
            state: None,
            sent: true,
            whole: true,
        });
        true
    }
}

/// The Local Workspace a pending move is of is in the list, and not moved yet.
fn move_from(workspaces: &[Entry], m: &PendingMove) -> bool {
    workspaces
        .iter()
        .any(|e| e.id == m.id && e.kind == Kind::Local && e.moved_to.is_none())
}

/// The Team Workspace a pending move goes to is in the list.
fn move_to(workspaces: &[Entry], m: &PendingMove) -> bool {
    m.origin == SOME_SERVER || workspaces.iter().any(|e| e.is_team_at(&m.origin))
}

/// See [`Registry::not_sent`].
fn not_sent(stored: &Stored, id: &str, to: Option<&str>) -> Result<(), String> {
    let mut moves = stored.pending_moves.iter();
    let sent = moves.find(|m| m.sent && (m.id == id || to == Some(m.origin.as_str())));
    let Some(sent) = sent else {
        return Ok(());
    };
    let entry = stored.workspaces.iter().find(|e| e.id == sent.id);
    Err(format!(
        "“{}” was sent to {}, and it is not known whether it arrived. Open the team workspace \
         there to find out, or cancel the move to go on working in this copy. If it did arrive, \
         it stays there as well, and what you change here from then on does not reach it.",
        entry.map_or("The workspace", |e| e.name.as_str()),
        host_name(&sent.origin)
    ))
}

pub struct Registry {
    config: PathBuf,
    data: PathBuf,
    /// Where earlier versions kept Local Workspaces' folders, when those are other folders
    /// (Windows: the roaming one, see `datadir`; the folders from before the rename, see
    /// `rename`), in the order they are looked in. A Workspace whose folder could not be
    /// moved from one is used from there.
    legacy: Vec<PathBuf>,
    /// What the start screen says once: the list was damaged, and what became of it.
    notice: Mutex<Option<String>>,
}

impl Registry {
    #[cfg(test)]
    pub fn new(config: PathBuf, data: PathBuf) -> Registry {
        Registry::with_legacy(config, data, Vec::new())
    }

    /// As [`Registry::new`], with the data folders of earlier versions: a Local Workspace's
    /// folder that is in one of them and not in `data` is used from there.
    pub fn with_legacy(config: PathBuf, data: PathBuf, legacy: Vec<PathBuf>) -> Registry {
        Registry {
            config,
            data,
            legacy,
            notice: Mutex::new(None),
        }
    }

    /// Every Workspace, the one opened most recently first; those never opened last.
    pub fn list(&self) -> Result<Vec<Entry>, String> {
        let mut list = self.load()?.workspaces;
        // Stable: equals keep the file's order, where the newest is first.
        list.sort_by_key(|e| std::cmp::Reverse(e.last_opened.map_or(i64::MIN, |t| t)));
        Ok(list)
    }

    pub fn get(&self, id: &str) -> Result<Entry, String> {
        find(&mut self.load()?, id).cloned()
    }

    /// Makes a Local Workspace: its entry and its (empty) directory. Without a name it is
    /// called after its Preset, made unique ("Tutorial", "Tutorial 2").
    pub fn create_local(&self, preset: &str, name: Option<&str>) -> Result<Entry, String> {
        let default = preset_name(preset).ok_or("There is no such kind of workspace.")?;
        let name = name.map(clean_name).transpose()?;
        self.update(|stored| {
            let name = name.unwrap_or_else(|| unique_name(&stored.workspaces, default));
            let entry = Entry {
                id: new_id(),
                kind: Kind::Local,
                name,
                preset: Some(preset.to_owned()),
                address: None,
                last_opened: None,
                port: choose_port(&ports_in_use(&stored.workspaces, ""), candidates()),
                last_backup: None,
                moved_to: None,
                outdated_said: None,
            };
            create_private_dir(&self.local_dir(&entry.id))
                .map_err(|_| "The workspace could not be made on this computer.".to_owned())?;
            stored.workspaces.insert(0, entry.clone());
            Ok(entry)
        })
    }

    /// Remembers a Team Workspace by its server origin (as `parse_server_address` returns
    /// it); the same address is remembered once. Its name is the address's host.
    pub fn remember_team(&self, origin: &str) -> Result<Entry, String> {
        let origin = parse_server_address(origin)?;
        self.update(|stored| {
            if let Some(entry) = stored
                .workspaces
                .iter()
                .find(|e| e.address.as_deref() == Some(origin.as_str()))
            {
                return Ok(entry.clone());
            }
            let entry = Entry::team(&origin);
            stored.workspaces.insert(0, entry.clone());
            Ok(entry)
        })
    }

    /// Makes a Local Workspace from a Workspace file (Contract C's `workspace_import`): its
    /// entry, named after the file (`stem`, its name without the extension) made unique, and
    /// its directory, into which `import` copies the file's database (it is given where the
    /// database goes, and returns the Preset id the file was made from, if any). When
    /// `import` fails, nothing is kept: no entry, no directory.
    pub fn import_local(
        &self,
        stem: &str,
        import: impl FnOnce(&Path) -> Result<Option<String>, String>,
    ) -> Result<Entry, String> {
        let base = crate::portable::workspace_name_from_file(stem, MAX_NAME_CHARS);
        self.update(|stored| {
            let mut entry = Entry {
                id: new_id(),
                kind: Kind::Local,
                name: unique_name(&stored.workspaces, &base),
                preset: None,
                address: None,
                last_opened: None,
                port: choose_port(&ports_in_use(&stored.workspaces, ""), candidates()),
                last_backup: None,
                moved_to: None,
                outdated_said: None,
            };
            let dir = self.local_dir(&entry.id);
            create_private_dir(&dir)
                .map_err(|_| "The workspace could not be made on this computer.".to_owned())?;
            match import(&self.db_path(&entry.id)) {
                Ok(preset) => entry.preset = preset.filter(|p| preset_name(p).is_some()),
                Err(message) => {
                    let _ = fs::remove_dir_all(&dir);
                    return Err(message);
                }
            }
            stored.workspaces.insert(0, entry.clone());
            Ok(entry)
        })
    }

    /// Notes when the newest backup of a Local Workspace was made.
    pub fn set_last_backup(&self, id: &str, at: Option<i64>) -> Result<(), String> {
        self.update(|stored| {
            let entry = find(stored, id)?;
            if entry.kind == Kind::Local {
                entry.last_backup = at.filter(|t| *t >= 0);
            }
            Ok(())
        })
    }

    /// Notes that the "server is outdated" message was shown for `key`. `false` when it was
    /// already shown for that key (or the Workspace is not there): then it is not shown again.
    pub fn say_outdated_once(&self, id: &str, key: &str) -> bool {
        let mut first = false;
        let noted = self.update(|stored| {
            let entry = find(stored, id)?;
            first = entry.outdated_said.as_deref() != Some(key);
            entry.outdated_said = Some(key.to_owned());
            Ok(())
        });
        noted.is_ok() && first
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let name = clean_name(name)?;
        self.update(|stored| {
            find(stored, id)?.name = name;
            Ok(())
        })
    }

    /// Forgets a Workspace. A Local Workspace's files are deleted for good first; if that
    /// fails, it stays in the list. The caller makes sure it is not open.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.update(|stored| {
            let entry = find(stored, id)?.clone();
            if entry.kind == Kind::Team {
                not_sent(stored, id, entry.address.as_deref())?;
            }
            if entry.kind == Kind::Local {
                // Both copies, when an earlier version's was left behind by the move to the
                // local folder (`datadir`): removed is removed.
                for dir in self.local_dirs(id) {
                    match fs::remove_dir_all(dir) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(_) => {
                            return Err("The workspace's files could not be deleted.".to_owned());
                        }
                    }
                }
            }
            stored.workspaces.retain(|e| e.id != id);
            if stored.open_next.as_deref() == Some(id) {
                stored.open_next = None;
            }
            // A move from or to it goes with it.
            Ok(stored.drop_stale_moves(None))
        })
        .map(|dropped| self.delete_move_files(&dropped))
    }

    // ---- moving a Local Workspace onto a Team server (docs/specs/team-move.md) ----------

    /// Where the Workspace files of pending moves wait: a private directory of the app's
    /// data directory.
    pub fn moves_dir(&self) -> PathBuf {
        self.data.join(MOVES_DIR)
    }

    /// A new name for a move's Workspace file, in [`Registry::moves_dir`] (made, owner-only,
    /// if it is not there), and its path. Nothing is written to it.
    pub fn new_move_file(&self) -> Result<(String, PathBuf), String> {
        create_private_dir(&self.moves_dir())
            .map_err(|_| "The workspace could not be copied on this computer.".to_owned())?;
        let name = new_move_name();
        let path = self.moves_dir().join(&name);
        Ok((name, path))
    }

    /// Remembers that the Local Workspace `id` is being moved to the Team Workspace at
    /// `origin` (which must already be remembered), its file `file` (from
    /// [`Registry::new_move_file`]) written at `at`, of the Workspace's database as `state`
    /// says it was (`moving::Made`). An earlier pending move to that origin, or of that
    /// Workspace, is replaced and its file deleted; not one that was sent and not answered for
    /// ([`Registry::not_sent`]).
    pub fn add_pending_move(
        &self,
        id: &str,
        origin: &str,
        file: &str,
        at: i64,
        state: Option<String>,
    ) -> Result<(), String> {
        const NOT_KEPT: &str = "The move could not be prepared on this computer.";
        if !valid_move_file(file) {
            return Err(NOT_KEPT.to_owned());
        }
        let dropped = self.update(|stored| {
            let entry = find(stored, id)?;
            if entry.kind != Kind::Local {
                return Err("Only a workspace on this computer can be moved.".to_owned());
            }
            not_sent(stored, id, Some(origin))?;
            let mut dropped = Vec::new();
            stored.pending_moves.retain(|m| {
                let replaced = m.origin == origin || m.id == id;
                if replaced && m.file != file {
                    dropped.push(m.file.clone());
                }
                !replaced
            });
            stored.pending_moves.push(PendingMove {
                id: id.to_owned(),
                origin: origin.to_owned(),
                file: file.to_owned(),
                at,
                state,
                sent: false,
                whole: false,
            });
            // Kept only when both Workspaces are in the list.
            dropped.extend(stored.drop_stale_moves(None));
            if !stored.pending_moves.iter().any(|m| m.file == file) {
                return Err(NOT_KEPT.to_owned());
            }
            Ok(dropped)
        })?;
        self.delete_move_files(&dropped);
        Ok(())
    }

    /// Drops the pending moves that are a week old or whose Workspaces are gone, with their
    /// files.
    pub fn prune_moves(&self, now: i64) {
        // Not even read when there is nothing to drop: no write of the list either.
        let stale = {
            let stored = self.load();
            stored.is_ok_and(|mut stored| !stored.drop_stale_moves(Some(now)).is_empty())
        };
        if stale && let Ok(dropped) = self.update(|stored| Ok(stored.drop_stale_moves(Some(now)))) {
            self.delete_move_files(&dropped);
        }
    }

    /// Deletes every file in [`Registry::moves_dir`] that no pending move names: what a move
    /// cut short left behind (the app quit while the file was written). Run when the app
    /// starts, before anything can be writing there.
    pub fn sweep_moves(&self) {
        // A list that cannot be read may name any of them.
        let Ok(stored) = self.load() else {
            return;
        };
        let named: Vec<String> = stored.pending_moves.into_iter().map(|m| m.file).collect();
        for entry in fs::read_dir(self.moves_dir())
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_file = entry.file_type().is_ok_and(|t| t.is_file());
            if is_file && !named.contains(&name) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// The pending move to `origin`, if there is one (stale ones are dropped first).
    pub fn pending_move(&self, origin: &str, now: i64) -> Result<Option<PendingMove>, String> {
        self.prune_moves(now);
        let mut moves = self.load()?.pending_moves.into_iter();
        Ok(moves.find(|m| m.origin == origin))
    }

    /// The path of a pending move's file.
    pub fn move_file_path(&self, pending: &PendingMove) -> PathBuf {
        // Checked by `valid_move_file`: a plain name, so this stays in the directory.
        self.moves_dir().join(&pending.file)
    }

    /// Whether a pending move's file is there and holds the Local Workspace as it is now.
    pub fn up_to_date(&self, pending: &PendingMove) -> bool {
        pending.state.is_some()
            && pending.state == moving::state_of(&self.db_path(&pending.id))
            && self.move_file_path(pending).is_file()
    }

    /// Gives the pending move `pending` the file `made` in place of its own, which is deleted.
    /// When the move is not there any more, or is another by now, `made` is deleted instead.
    pub fn replace_move_file(&self, pending: &PendingMove, made: &Made) -> Result<(), String> {
        let old = self.update(|stored| {
            let mut moves = stored.pending_moves.iter_mut();
            Ok(match moves.find(|m| m.file == pending.file) {
                Some(m) => {
                    m.state = made.state.clone();
                    std::mem::replace(&mut m.file, made.file.clone())
                }
                None => made.file.clone(),
            })
        });
        let deleted = old.as_ref().unwrap_or(&made.file);
        self.delete_move_files(std::slice::from_ref(deleted));
        old.map(|_| ())
    }

    /// What there is to hand over to the page of `origin`: the name of the Workspace being
    /// moved there and the size of its file. `None` when nothing is being moved there, or its
    /// file is gone (the move is then dropped; `moving::hand_over` makes the file again
    /// first). A move that was sent is told also without its file, with the size of the
    /// database, which is about the same.
    pub fn handover(&self, origin: &str, now: i64) -> Result<Option<Handover>, String> {
        let Some(pending) = self.pending_move(origin, now)? else {
            return Ok(None);
        };
        let name = self.get(&pending.id)?.name;
        let sent = pending.sent;
        let file_at = |path: PathBuf| fs::metadata(path).ok().filter(|m| m.is_file());
        let size = match file_at(self.move_file_path(&pending)) {
            Some(file) => file.len(),
            None if sent => file_at(self.db_path(&pending.id)).map_or(0, |db| db.len()),
            None => {
                self.forget_move(origin);
                return Ok(None);
            }
        };
        Ok(Some(Handover { name, size, sent }))
    }

    /// The path of the file the page of `origin` takes (`moveFile`); `None` when nothing is
    /// being moved there. From its beginning on (`first`), the Workspace counts as sent, until
    /// `moveDone`. (`moving::give` makes the file again first when it has to be.)
    pub fn give_move_file(
        &self,
        origin: &str,
        now: i64,
        first: bool,
    ) -> Result<Option<PathBuf>, String> {
        let Some(pending) = self.pending_move(origin, now)? else {
            return Ok(None);
        };
        if first && !pending.sent {
            self.set_sent(origin, true)?;
        }
        Ok(Some(self.move_file_path(&pending)))
    }

    /// Notes whether the file of the pending move to `origin` was sent and not answered for.
    fn set_sent(&self, origin: &str, sent: bool) -> Result<(), String> {
        self.update_sent(|stored, noted| {
            let mut moves = stored.pending_moves.iter_mut();
            match moves.find(|m| m.origin == origin) {
                Some(m) => self.count_as(m, sent, m.whole, noted),
                None => Ok(()),
            }
        })
    }

    /// [`Registry::update`], for a change that may note in a Workspace's folder that it was
    /// sent. When the list cannot be saved nothing goes, so a note that is new goes again: it
    /// would hold the copy for a file that was never sent.
    fn update_sent(
        &self,
        change: impl FnOnce(&mut Stored, &mut Option<String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut noted = None;
        let updated = self.update(|stored| change(stored, &mut noted));
        match (updated, noted) {
            (Err(error), Some(id)) if self.delete_sent_note(&id).is_err() => Err(format!(
                "{error} And although nothing was sent, this workspace may say that it was: \
                 cancel its move on the start screen then."
            )),
            (updated, _) => updated,
        }
    }

    /// Changes what is known of a sent move, in its Workspace's folder first ([`SENT_FILE`]);
    /// `noted` gets the Workspace's id when it has a note there that it had not before.
    fn count_as(
        &self,
        m: &mut PendingMove,
        sent: bool,
        whole: bool,
        noted: &mut Option<String>,
    ) -> Result<(), String> {
        if !sent {
            self.delete_sent_note(&m.id)?;
        } else if !m.sent {
            self.write_note(SENT_FILE, &m.id, &m.origin);
            *noted = Some(m.id.clone());
        }
        (m.sent, m.whole) = (sent, whole);
        Ok(())
    }

    /// Notes what becomes known of the move `of` while the app sends its file (`sending`);
    /// `of` is the move as it was before. An error when the file is to go and the move is not
    /// there any more. Another move of the same Workspace to the same server is not meant.
    pub fn news(&self, of: &PendingMove, news: News) -> Result<(), String> {
        let this = |m: &PendingMove| (&m.id, &m.origin, m.at) == (&of.id, &of.origin, of.at);
        let (sent, whole) = match news {
            News::Arrived => return self.finish(this),
            News::Going => (true, of.whole),
            News::Whole => (true, true),
            // An earlier file of it may still arrive, or have arrived.
            News::NotThere => (of.sent, of.whole),
            // And that a page says later that the server refused this one is not that.
            News::NotEmpty => (of.sent, of.whole || of.sent),
        };
        self.update_sent(
            |stored, noted| match stored.pending_moves.iter_mut().find(|m| this(m)) {
                Some(m) => self.count_as(m, sent, whole, noted),
                None if matches!(news, News::Going | News::Whole) => {
                    Err("The move was cancelled; nothing was sent.".to_owned())
                }
                None => Ok(()),
            },
        )
    }

    /// Refuses, with a sentence, what must wait while the Local Workspace `id` was sent to a
    /// Team server and it is not known whether it arrived: changing it here (what is changed
    /// would be missing there), and replacing its move, also by one of another Workspace to
    /// the same server (`to`).
    pub fn not_sent(&self, id: &str, to: Option<&str>) -> Result<(), String> {
        not_sent(&self.load()?, id, to)
    }

    /// The Workspace `id` as it is now, to open it; refused as [`Registry::not_sent`] says.
    pub fn to_open(&self, id: &str) -> Result<Entry, String> {
        self.not_sent(id, None)?;
        self.get(id)
    }

    /// The pending move of the Local Workspace `id`.
    pub fn move_of(&self, id: &str) -> Result<Option<PendingMove>, String> {
        let mut moves = self.load()?.pending_moves.into_iter();
        Ok(moves.find(|m| m.id == id))
    }

    /// The origin of the Team server a move of the Local Workspace `id` is waiting for.
    pub fn move_waiting(&self, id: &str) -> Result<Option<String>, String> {
        Ok(self.move_of(id)?.map(|m| m.origin))
    }

    // ---- what a Local Workspace's folder says of its move ----

    /// Writes the notes that are missing: [`MOVED_FILE`] for every moved Workspace and
    /// [`SENT_FILE`] for every sent one, of an earlier version. Run when the app starts.
    pub fn write_notes(&self) {
        let Ok(stored) = self.load() else {
            return;
        };
        let moved = stored.workspaces.iter().filter(|e| e.read_only());
        let moved = moved.filter_map(|e| Some((MOVED_FILE, &e.id, e.moved_to.as_ref()?)));
        let sent = stored.pending_moves.iter().filter(|m| m.sent);
        let sent = sent.map(|m| (SENT_FILE, &m.id, &m.origin));
        for (file, id, to) in moved.chain(sent) {
            if self.note(file, id).is_none() {
                self.write_note(file, id, to);
            }
        }
    }

    /// The server that the note `file` of the Local Workspace `id` names. `None` when there is
    /// no such note, and only then.
    fn note(&self, file: &str, id: &str) -> Option<String> {
        let path = self.local_dir(id).join(file);
        // That a folder cannot be looked in says nothing.
        if !path.is_file() {
            return None;
        }
        let mut text = String::new();
        let read = fs::File::open(path).and_then(|f| f.take(1000).read_to_string(&mut text));
        let to = read.ok().and_then(|_| parse_server_address(&text).ok());
        Some(to.unwrap_or_else(|| SOME_SERVER.to_owned()))
    }

    /// Writes a note, whole or not at all. Not when the Workspace's folder is gone.
    fn write_note(&self, file: &str, id: &str, to: &str) {
        const FAILED: &str = "it could not be written";
        let write = |tmp: &Path| {
            let mut file = fs::File::create(tmp)?;
            file.write_all(format!("{to}\n").as_bytes())?;
            file.sync_all()
        };
        let path = self.local_dir(id).join(file);
        let written = crate::portable::write_replacing(
            &path,
            |tmp| write(tmp).map_err(|e| e.to_string()),
            FAILED,
        );
        if let Err(error) = written {
            // The list says it; tried again at the next start.
            eprintln!("Infall: {}: {error}", path.display());
        }
    }

    /// The Workspace is not held any more by a file that was sent. An error when it still would
    /// be, because the note stays.
    fn delete_sent_note(&self, id: &str) -> Result<(), String> {
        match fs::remove_file(self.local_dir(id).join(SENT_FILE)) {
            Err(e) if self.note(SENT_FILE, id).is_some() => {
                eprintln!("Infall: a note of a sent workspace stays: {e}");
                Err(
                    "This workspace could not be freed for changes: a file in its folder could \
                     not be deleted. Try again."
                        .to_owned(),
                )
            }
            _ => Ok(()),
        }
    }

    /// The list with what the folders of the Local Workspaces say, also when it does not say so:
    /// a copy that was moved is moved, and one that was sent has a sent move, to a server that
    /// is in the list again. Kept when that is new, so that it is the same move from then on.
    fn with_notes(&self, mut stored: Stored) -> Stored {
        for entry in &mut stored.workspaces {
            let known = |to: &String| to != SOME_SERVER;
            if entry.kind == Kind::Local && !entry.moved_to.as_ref().is_some_and(known) {
                let note = self.note(MOVED_FILE, &entry.id);
                entry.moved_to = note.or(entry.moved_to.take());
            }
        }
        let mut sent = Vec::new();
        for entry in &stored.workspaces {
            if entry.kind == Kind::Local
                && entry.moved_to.is_none()
                && let Some(to) = self.note(SENT_FILE, &entry.id)
            {
                sent.push((entry.id.clone(), to));
            }
        }
        let mut new = false;
        for (id, to) in sent {
            new |= stored.add_sent(&id, to);
        }
        if new {
            let _ = self.save(&stored);
        }
        stored
    }

    /// The server of `origin` has the Workspace (`moveDone({ ok: true })`): the Local
    /// Workspace is marked as moved there, and the pending move is forgotten with its file.
    /// Nothing happens when nothing is being moved there.
    pub fn finish_move(&self, origin: &str) -> Result<(), String> {
        self.finish(|m| m.origin == origin)
    }

    fn finish(&self, which: impl Fn(&PendingMove) -> bool) -> Result<(), String> {
        let dropped = self.update(|stored| {
            let Some(at) = stored.pending_moves.iter().position(which) else {
                return Ok(Vec::new());
            };
            let pending = stored.pending_moves.remove(at);
            if let Some(entry) = stored
                .workspaces
                .iter_mut()
                .find(|e| e.id == pending.id && e.kind == Kind::Local)
            {
                entry.moved_to = Some(pending.origin.clone());
                // Before the list is saved: whatever happens in between, it is not writable.
                self.write_note(MOVED_FILE, &pending.id, &pending.origin);
                // Moved counts for more, should this one stay.
                let _ = self.delete_sent_note(&pending.id);
            }
            Ok(vec![pending.file])
        })?;
        self.delete_move_files(&dropped);
        Ok(())
    }

    /// What `moveDone({ ok, cancel })` from the page of `origin` does: `ok` finishes the move
    /// (`cancel` is not looked at), `cancel` alone cancels it, neither keeps it for another
    /// try, and then it is not sent any more, except while a file that the app itself sent
    /// whole is not answered for ([`PendingMove::whole`]): the page cannot know about that one.
    /// `false` when nothing is being moved there (the page is then refused); not when the app
    /// has noted by itself that it arrived.
    pub fn move_done(
        &self,
        origin: &str,
        ok: bool,
        cancel: bool,
        now: i64,
    ) -> Result<bool, String> {
        let Some(pending) = self.pending_move(origin, now)? else {
            let there = |e: &Entry| e.read_only() && e.moved_to.as_deref() == Some(origin);
            return Ok(ok && self.load()?.workspaces.iter().any(there));
        };
        if ok {
            self.finish_move(origin)?;
        } else if cancel {
            self.cancel_move(origin)?;
        } else if !pending.whole {
            self.set_sent(origin, false)?;
        }
        Ok(true)
    }

    /// The server of `origin` cannot take the Workspace (`moveDone({ ok: false, cancel: true })`):
    /// the pending move is forgotten with its file, and the Local Workspace stays as it was
    /// (not marked as moved). Nothing happens when nothing is being moved there.
    pub fn cancel_move(&self, origin: &str) -> Result<(), String> {
        self.drop_moves(|m| m.origin == origin)
    }

    /// The Member cancels the move of the Local Workspace `id` on the start screen: as
    /// [`Registry::cancel_move`].
    pub fn cancel_move_of(&self, id: &str) -> Result<(), String> {
        self.drop_moves(|m| m.id == id)
    }

    fn drop_moves(&self, which: impl Fn(&PendingMove) -> bool) -> Result<(), String> {
        let dropped = self.update(|stored| {
            for m in stored.pending_moves.iter().filter(|m| m.sent && which(m)) {
                self.delete_sent_note(&m.id)?;
            }
            let mut dropped = Vec::new();
            stored.pending_moves.retain(|m| {
                let drop = which(m);
                if drop {
                    dropped.push(m.file.clone());
                }
                !drop
            });
            Ok(dropped)
        })?;
        self.delete_move_files(&dropped);
        Ok(())
    }

    /// Forgets the pending move to `origin` and deletes its file.
    fn forget_move(&self, origin: &str) {
        let _ = self.cancel_move(origin);
    }

    fn delete_move_files(&self, files: &[String]) {
        for file in files.iter().filter(|f| valid_move_file(f)) {
            let _ = fs::remove_file(self.moves_dir().join(file));
        }
    }

    /// Notes that the Workspace was opened at `now` (unix ms).
    pub fn opened(&self, id: &str, now: i64) -> Result<(), String> {
        self.update(|stored| {
            find(stored, id)?.last_opened = Some(now);
            Ok(())
        })
    }

    /// Asks for the Workspace to be opened when the app next starts.
    pub fn set_open_next(&self, id: &str) -> Result<(), String> {
        self.update(|stored| {
            find(stored, id)?;
            stored.open_next = Some(id.to_owned());
            Ok(())
        })
    }

    /// The Workspace asked for by [`Registry::set_open_next`], if any. Asked once: it is
    /// forgotten here, so that a Workspace that fails to open cannot do so at every start.
    pub fn take_open_next(&self) -> Result<Option<Entry>, String> {
        self.update(|stored| {
            let id = stored.open_next.take();
            Ok(id.and_then(|id| stored.workspaces.iter().find(|e| e.id == id).cloned()))
        })
    }

    /// The port a Local Workspace's server asks for. An entry without one (made by an
    /// earlier version, or whose port clashed with another entry's) is given one now: a
    /// port that is free at this moment and that no other entry has.
    pub fn port_for(&self, id: &str) -> Result<Option<u16>, String> {
        self.update(|stored| {
            let in_use = ports_in_use(&stored.workspaces, id);
            let entry = find(stored, id)?;
            if entry.kind != Kind::Local {
                return Ok(None);
            }
            if entry.port.is_none() {
                entry.port = choose_port(&in_use, candidates());
            }
            Ok(entry.port)
        })
    }

    /// Where a Local Workspace's database is (its directory is made with the entry).
    pub fn db_path(&self, id: &str) -> PathBuf {
        self.local_dir(id).join(DB_FILE)
    }

    /// Where its automatic backups are kept (docs/specs/portability.md, decision 2): inside
    /// its directory, so removing the Workspace removes them with it.
    pub fn backups_dir(&self, id: &str) -> PathBuf {
        self.local_dir(id).join(crate::portable::BACKUP_DIR)
    }

    /// A Local Workspace's directory: its database, the files the server keeps beside it,
    /// and its backups. What the start screen shows in the file manager.
    pub fn local_dir(&self, id: &str) -> PathBuf {
        // Ids are checked when read (`valid_id`), so this stays inside the data directory.
        let here = self.data.join(LOCAL_DIR).join(id);
        if here.exists() {
            return here;
        }
        self.legacy
            .iter()
            .map(|old| old.join(LOCAL_DIR).join(id))
            .find(|there| there.is_dir())
            .unwrap_or(here)
    }

    /// Every folder a Local Workspace may have: in the data folder, and in earlier
    /// versions' (see [`Registry::with_legacy`]).
    fn local_dirs(&self, id: &str) -> Vec<PathBuf> {
        let mut dirs = vec![self.data.join(LOCAL_DIR).join(id)];
        dirs.extend(self.legacy.iter().map(|old| old.join(LOCAL_DIR).join(id)));
        dirs
    }

    /// What there is to say about a list that was damaged; said once.
    pub fn take_notice(&self) -> Option<String> {
        self.notice.lock().unwrap().take()
    }

    fn load(&self) -> Result<Stored, String> {
        let mut tries = 1;
        loop {
            match self.read() {
                Read::Missing => return Ok(self.migrate()),
                Read::Parsed(stored) => return Ok(self.with_notes(stored)),
                Read::Damaged { found, kept } => {
                    return self.repair(&found, self.with_notes(kept));
                }
                Read::Unreadable(_) if tries < READ_TRIES => {
                    tries += 1;
                    std::thread::sleep(READ_AGAIN_EVERY);
                }
                Read::Unreadable(error) => {
                    let path = self.config.join(FILE);
                    eprintln!("Infall: {} could not be read: {error}", path.display());
                    return Err(format!(
                        "The list of your workspaces could not be read. Nothing was changed. \
                         Another program may be using the file, or you may not be allowed to \
                         open it: {}",
                        path.display()
                    ));
                }
            }
        }
    }

    fn read(&self) -> Read {
        match fs::read(self.config.join(FILE)) {
            Ok(found) => parse(found),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Read::Missing,
            Err(e) => Read::Unreadable(e),
        }
    }

    /// Makes a list again from a damaged one (`found`, of which `kept` still made sense): the
    /// Local Workspaces whose folders are there and that it no longer names are added, under
    /// a plain name (a Workspace's folder does not say its name), with the Preset its database
    /// names and, if it was moved, read-only. The damaged file is copied aside first; when that fails, or a folder cannot be looked in, nothing is changed.
    fn repair(&self, found: &[u8], mut kept: Stored) -> Result<Stored, String> {
        let failed = |error: io::Error| {
            eprintln!("Infall: the damaged list was not repaired: {error}");
            format!(
                "The list of your workspaces is damaged and could not be repaired. Nothing \
                 was changed. The list is here: {}",
                self.config.join(FILE).display()
            )
        };
        let lost = self.unlisted(&kept.workspaces).map_err(failed)?;
        let aside = self.keep_aside(found).map_err(failed)?;
        let recovered = lost.len();
        for (id, changed) in lost {
            let preset = infall_server::local::preset_of(&self.db_path(&id));
            let moved_to = self.note(MOVED_FILE, &id);
            kept.workspaces.push(Entry {
                id,
                kind: Kind::Local,
                name: unique_name(&kept.workspaces, RECOVERED_NAME),
                preset: preset.map(|p| p.id().to_owned()),
                address: None,
                last_opened: changed,
                port: None,
                last_backup: None,
                moved_to,
                outdated_said: None,
            });
        }
        // Those listed again may have been sent.
        let kept = self.with_notes(kept);
        self.save(&kept).map_err(failed)?;
        *self.notice.lock().unwrap() = Some(damaged_notice(recovered, &aside));
        Ok(kept)
    }

    /// The Local Workspaces that have a folder with a database and are not in `list`: their
    /// ids, and when each database last changed (unix ms). The last changed is first.
    fn unlisted(&self, list: &[Entry]) -> io::Result<Vec<(String, Option<i64>)>> {
        let mut lost: Vec<(String, Option<i64>)> = Vec::new();
        for root in std::iter::once(&self.data).chain(&self.legacy) {
            let folders = match fs::read_dir(root.join(LOCAL_DIR)) {
                Ok(folders) => folders,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            for folder in folders {
                let folder = folder?;
                let Ok(id) = folder.file_name().into_string() else {
                    continue;
                };
                let known = list.iter().any(|e| e.id == id) || lost.iter().any(|l| l.0 == id);
                if known || !valid_id(&id) {
                    continue;
                }
                let Ok(database) = fs::metadata(folder.path().join(DB_FILE)) else {
                    continue;
                };
                if database.is_file() {
                    let changed = database.modified().ok();
                    let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
                    lost.push((id, changed.map(|t| t.as_millis() as i64)));
                }
            }
        }
        lost.sort_by_key(|(_, changed)| std::cmp::Reverse(*changed));
        Ok(lost)
    }

    /// Keeps a copy of a damaged list beside it, under the first name that is free: an
    /// earlier one is never written over. The same bytes are kept once.
    fn keep_aside(&self, found: &[u8]) -> io::Result<PathBuf> {
        for name in aside_names() {
            let path = self.config.join(name);
            match fs::File::create_new(&path) {
                Ok(mut file) => {
                    let written = file.write_all(found).and_then(|()| file.sync_all());
                    if let Err(error) = written {
                        drop(file);
                        let _ = fs::remove_file(&path);
                        return Err(error);
                    }
                    return Ok(path);
                }
                Err(_) if fs::read(&path).is_ok_and(|kept| kept == found) => return Ok(path),
                Err(_) if fs::symlink_metadata(&path).is_ok() => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The address an earlier version saved becomes a Team Workspace, kept straight away
    /// so its id stays the same.
    fn migrate(&self) -> Stored {
        let mut stored = Stored::default();
        let old = fs::read_to_string(self.config.join(OLD_FILE)).ok();
        let address = old
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.get("server")?.as_str().map(str::to_owned))
            .and_then(|s| parse_server_address(&s).ok());
        if let Some(origin) = address {
            stored.workspaces.push(Entry {
                id: MIGRATED_ID.to_owned(),
                kind: Kind::Team,
                name: host_name(&origin),
                preset: None,
                address: Some(origin),
                last_opened: None,
                port: None,
                last_backup: None,
                moved_to: None,
                outdated_said: None,
            });
            let _ = self.save(&stored);
        }
        stored
    }

    fn update<T>(
        &self,
        change: impl FnOnce(&mut Stored) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut stored = self.load()?;
        let result = change(&mut stored)?;
        self.save(&stored)
            .map_err(|_| "The list of workspaces could not be saved on this computer.")?;
        Ok(result)
    }

    fn save(&self, stored: &Stored) -> io::Result<()> {
        fs::create_dir_all(&self.config)?;
        let text = serde_json::to_string_pretty(stored)?;
        let tmp = self.config.join(format!("{FILE}.tmp"));
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, self.config.join(FILE))
    }
}

enum Read {
    Missing,
    /// It is there and could not be read: what it says is not known.
    Unreadable(io::Error),
    /// Not a list, or one with entries that make no sense: its bytes, and what does.
    Damaged {
        found: Vec<u8>,
        kept: Stored,
    },
    Parsed(Stored),
}

/// The names a damaged list is kept under, in the order they are tried.
fn aside_names() -> impl Iterator<Item = String> {
    (1..=100).map(|n| match n {
        1 => format!("{FILE}.damaged"),
        n => format!("{FILE}.damaged-{n}"),
    })
}

/// What the start screen says when the list was damaged: `recovered` Local Workspaces were
/// listed again from their folders, and the damaged list is at `aside`.
fn damaged_notice(recovered: usize, aside: &Path) -> String {
    let again = match recovered {
        0 => String::new(),
        1 => format!(
            " One workspace on this computer is listed again as “{RECOVERED_NAME}”: its name was \
             lost, what is in it was not."
        ),
        n => format!(
            " {n} workspaces on this computer are listed again as “{RECOVERED_NAME}”: their \
             names were lost, what is in them was not."
        ),
    };
    format!(
        "The list of your workspaces was damaged.{again} If a team workspace is missing, \
         connect to its server again. The damaged list is kept here: {}",
        aside.display()
    )
}

fn parse(found: Vec<u8>) -> Read {
    let value = serde_json::from_slice::<Value>(&found).ok();
    match value.as_ref().and_then(Value::as_object).map(from_object) {
        Some((stored, true)) => Read::Parsed(stored),
        Some((kept, false)) => Read::Damaged { found, kept },
        None => {
            let kept = salvage(&String::from_utf8_lossy(&found));
            Read::Damaged { found, kept }
        }
    }
}

/// The entries that are still whole in a text that is not a list (cut short, say).
fn salvage(text: &str) -> Stored {
    let (mut workspaces, mut moves) = (Vec::new(), Vec::new());
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        rest = &rest[at..];
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let value = values.next().and_then(Result::ok);
        let end = values.byte_offset();
        let known = value.is_some_and(|value| {
            if serde_json::from_value::<Entry>(value.clone()).is_ok() {
                workspaces.push(value);
                true
            } else if serde_json::from_value::<PendingMove>(value.clone()).is_ok() {
                moves.push(value);
                true
            } else {
                false
            }
        });
        // Not an entry: there may be one inside it.
        rest = &rest[if known { end } else { 1 }..];
    }
    let list = serde_json::json!({ "workspaces": workspaces, "pendingMoves": moves });
    from_object(list.as_object().expect("an object")).0
}

/// Reads what makes sense and drops the rest, entry by entry; and whether every Workspace in
/// it made sense.
fn from_object(object: &serde_json::Map<String, Value>) -> (Stored, bool) {
    let mut stored = Stored::default();
    let items = object.get("workspaces");
    // No list at all is an empty one; something else in its place is not.
    let mut whole = items.is_none_or(Value::is_array);
    for item in items.and_then(Value::as_array).into_iter().flatten() {
        let entry = serde_json::from_value::<Entry>(item.clone())
            .ok()
            .and_then(valid);
        whole &= entry.is_some();
        if let Some(mut entry) = entry
            && !stored.workspaces.iter().any(|e| e.id == entry.id)
        {
            // Two entries never share a port: the later one is given another when opened.
            if entry.port.is_some() && stored.workspaces.iter().any(|e| e.port == entry.port) {
                entry.port = None;
            }
            stored.workspaces.push(entry);
        }
    }
    stored.open_next = object
        .get("openNext")
        .and_then(Value::as_str)
        .filter(|id| stored.workspaces.iter().any(|e| e.id == *id))
        .map(str::to_owned);
    let moves = object.get("pendingMoves").and_then(Value::as_array);
    for item in moves.into_iter().flatten() {
        let Ok(mut pending) = serde_json::from_value::<PendingMove>(item.clone()) else {
            continue;
        };
        pending.sent |= pending.whole;
        match parse_server_address(&pending.origin) {
            Ok(origin) => pending.origin = origin,
            // By a note that does not say where to.
            Err(_) if pending.sent && pending.origin == SOME_SERVER => {}
            Err(_) => continue,
        }
        let plausible = valid_id(&pending.id)
            && valid_move_file(&pending.file)
            && pending.at >= 0
            && move_from(&stored.workspaces, &pending)
            && move_to(&stored.workspaces, &pending);
        let taken = stored
            .pending_moves
            .iter()
            .any(|m| m.origin == pending.origin || m.id == pending.id || m.file == pending.file);
        if plausible && !taken {
            stored.pending_moves.push(pending);
        }
    }
    // Those dropped here leave their files, which are cleared away at the next start.
    (stored, whole)
}

/// A new name for a move's file.
fn new_move_name() -> String {
    format!("{}.{}", new_id(), crate::portable::WORKSPACE_EXTENSION)
}

/// The name of a move's file: what [`new_move_name`] makes, and nothing else.
fn valid_move_file(name: &str) -> bool {
    name.strip_suffix(".infall").is_some_and(|stem| {
        stem.len() == 32
            && stem
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

fn valid(mut entry: Entry) -> Option<Entry> {
    if !valid_id(&entry.id) {
        return None;
    }
    entry.name = clean_name(&entry.name).ok()?;
    entry.last_opened = entry.last_opened.filter(|t| *t >= 0);
    entry.last_backup = entry
        .last_backup
        .filter(|t| *t >= 0 && entry.kind == Kind::Local);
    entry.port = entry
        .port
        .filter(|p| *p >= MIN_PORT && entry.kind == Kind::Local);
    match entry.kind {
        Kind::Local => {
            // Its files are still there whatever the Preset says: keep it, without one.
            entry.preset = entry.preset.filter(|p| preset_name(p).is_some());
            entry.address = None;
            // Moved somewhere this app would not go: it stays moved, read-only, but cannot
            // offer to open the server. Kept as moved rather than turned writable.
            entry.moved_to = entry
                .moved_to
                .map(|to| parse_server_address(&to).unwrap_or(to));
        }
        Kind::Team => {
            entry.address = Some(parse_server_address(entry.address.as_deref()?).ok()?);
            entry.preset = None;
            entry.moved_to = None;
        }
    }
    Some(entry)
}

/// An id is also a directory name: lowercase letters, digits and `-` only.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn find<'a>(stored: &'a mut Stored, id: &str) -> Result<&'a mut Entry, String> {
    stored
        .workspaces
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| "That workspace is no longer in the list.".to_owned())
}

fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "A workspace name must be 1 to {MAX_NAME_CHARS} characters."
        ));
    }
    Ok(name.to_owned())
}

fn unique_name(list: &[Entry], base: &str) -> String {
    let taken = |name: &str| list.iter().any(|e| e.name == name);
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .expect("some number is free")
}

/// The host of an origin, with its port when it has one (`localhost:8787`).
pub fn host_name(origin: &str) -> String {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    rest.to_owned()
}

/// Ports a Local Workspace may be given: above the well-known and below every system's
/// range for outgoing connections (Linux starts at 32768; macOS and Windows at 49152), so a
/// remembered port is seldom taken by chance.
const MIN_PORT: u16 = 20000;
const MAX_PORT: u16 = 32000;

/// The ports other entries than `except` (an id) have.
fn ports_in_use(list: &[Entry], except: &str) -> Vec<u16> {
    list.iter()
        .filter(|e| e.id != except)
        .filter_map(|e| e.port)
        .collect()
}

/// Random ports in the range, a few dozen of them.
fn candidates() -> impl Iterator<Item = u16> {
    (0..64).map(|_| {
        let mut bytes = [0u8; 2];
        getrandom::fill(&mut bytes).expect("the operating system provides random bytes");
        MIN_PORT + u16::from_le_bytes(bytes) % (MAX_PORT - MIN_PORT)
    })
}

/// The first candidate that no entry has and that can be listened on now. `None` when
/// none is: the server then gets a port from the OS at each start, and another is tried
/// at the next open.
fn choose_port(in_use: &[u16], candidates: impl Iterator<Item = u16>) -> Option<u16> {
    candidates
        .filter(|p| *p >= MIN_PORT && !in_use.contains(p))
        .find(|p| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, *p)).is_ok())
}

fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the operating system provides random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A directory only the owner can open (where the platform has such modes).
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// The name of a new Local Workspace's one Member: the operating system's user name, or
/// `Me` when there is none that can be used.
pub fn member_name() -> String {
    let var = if cfg!(windows) { "USERNAME" } else { "USER" };
    let user = std::env::var(var)
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok());
    member_name_from(user.as_deref())
}

fn member_name_from(user: Option<&str>) -> String {
    match user.map(str::trim) {
        Some(name)
            if !name.is_empty()
                && name.chars().count() <= 100
                && !name.chars().any(char::is_control) =>
        {
            name.to_owned()
        }
        _ => "Me".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dirs {
        _tmp: tempfile::TempDir,
        config: PathBuf,
        data: PathBuf,
    }

    fn dirs() -> Dirs {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let data = tmp.path().join("data");
        Dirs {
            _tmp: tmp,
            config,
            data,
        }
    }

    fn registry(d: &Dirs) -> Registry {
        Registry::new(d.config.clone(), d.data.clone())
    }

    #[test]
    fn a_workspace_left_in_the_old_data_folder_is_used_from_there_and_removed_whole() {
        let d = dirs();
        let old = d._tmp.path().join("roaming");
        // Made by an earlier version, in the old folder, and listed.
        let r = Registry::new(d.config.clone(), old.clone());
        let stayed = r.create_local("blank", None).unwrap();
        let moved = r.create_local("tutorial", None).unwrap();
        fs::write(r.db_path(&stayed.id), "db").unwrap();
        // `moved` went across (datadir::move_workspaces), `stayed` could not.
        let new_dir = d.data.join(LOCAL_DIR).join(&moved.id);
        fs::create_dir_all(new_dir.parent().unwrap()).unwrap();
        fs::rename(old.join(LOCAL_DIR).join(&moved.id), &new_dir).unwrap();

        let r = Registry::with_legacy(d.config.clone(), d.data.clone(), vec![old.clone()]);
        assert_eq!(r.list().unwrap().len(), 2, "the list is the same list");
        assert_eq!(
            r.local_dir(&stayed.id),
            old.join(LOCAL_DIR).join(&stayed.id)
        );
        assert_eq!(
            fs::read_to_string(r.db_path(&stayed.id)).unwrap(),
            "db",
            "the database is found where it stayed"
        );
        assert_eq!(r.local_dir(&moved.id), new_dir);
        // New Workspaces go to the new folder.
        let new = r.create_local("blank", None).unwrap();
        assert_eq!(r.local_dir(&new.id), d.data.join(LOCAL_DIR).join(&new.id));
        assert!(r.local_dir(&new.id).is_dir());
        // An old copy left beside a moved one (it could not be removed) is not used, and
        // goes when the Workspace is removed.
        fs::create_dir_all(old.join(LOCAL_DIR).join(&moved.id)).unwrap();
        assert_eq!(r.local_dir(&moved.id), new_dir);
        r.remove(&moved.id).unwrap();
        assert!(!new_dir.exists() && !old.join(LOCAL_DIR).join(&moved.id).exists());
        r.remove(&stayed.id).unwrap();
        assert!(!old.join(LOCAL_DIR).join(&stayed.id).exists());
    }

    #[test]
    fn an_empty_start() {
        let d = dirs();
        assert!(registry(&d).list().unwrap().is_empty());
        assert!(registry(&d).take_open_next().unwrap().is_none());
    }

    #[test]
    fn local_workspaces_are_named_after_their_preset_made_unique() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("tutorial", None).unwrap();
        let b = r.create_local("tutorial", None).unwrap();
        let c = r
            .create_local("literature-review", Some("  My reading "))
            .unwrap();
        let e = r.create_local("blank", None).unwrap();
        assert_eq!(a.name, "Tutorial");
        assert_eq!(b.name, "Tutorial 2");
        assert_eq!(c.name, "My reading");
        assert_eq!(e.name, "Blank");
        assert_eq!(a.kind, Kind::Local);
        assert_eq!(a.preset.as_deref(), Some("tutorial"));
        assert_eq!(a.address, None);
        assert_ne!(a.id, b.id);
        assert!(r.db_path(&a.id).parent().unwrap().is_dir());
        assert!(r.db_path(&a.id).starts_with(&d.data));
        assert!(!d.config.join("workspaces.json.tmp").exists());

        assert_eq!(
            r.create_local("nonsense", None),
            Err("There is no such kind of workspace.".to_owned())
        );
        assert!(r.create_local("blank", Some("   ")).is_err());
        assert!(r.create_local("blank", Some(&"x".repeat(81))).is_err());
        assert!(r.create_local("blank", Some("a\nb")).is_err());
        assert_eq!(r.list().unwrap().len(), 4);
    }

    #[test]
    fn newest_first_and_never_opened_last() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("blank", None).unwrap();
        let b = r.create_local("blank", None).unwrap();
        let c = r.create_local("blank", None).unwrap();
        r.opened(&a.id, 2000).unwrap();
        r.opened(&b.id, 1000).unwrap();
        let ids: Vec<_> = r.list().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, [a.id.clone(), b.id, c.id]);
        assert_eq!(r.get(&a.id).unwrap().last_opened, Some(2000));
    }

    #[test]
    fn the_entry_reads_as_the_start_screen_expects() {
        let entry = Entry {
            id: "x".into(),
            kind: Kind::Local,
            name: "Tutorial".into(),
            preset: Some("tutorial".into()),
            address: None,
            last_opened: Some(5),
            port: Some(24680),
            last_backup: Some(7),
            moved_to: None,
            outdated_said: None,
        };
        // The start screen does not see the port.
        assert_eq!(
            serde_json::to_value(entry.listed()).unwrap(),
            serde_json::json!({"id":"x","kind":"local","name":"Tutorial","preset":"tutorial","address":null,"lastOpened":5,"lastBackup":7,"movedTo":null,"moveWaiting":null,"moveSent":false,"files":null})
        );
        // With the PDFs the server crate counted (start_view fills it in).
        let mut listed = entry.listed();
        listed.files = Some(FilesSummary {
            count: 3,
            bytes: 4_200_000,
        });
        assert_eq!(
            serde_json::to_value(listed).unwrap()["files"],
            serde_json::json!({"count":3,"bytes":4_200_000})
        );
        let never = Entry {
            last_backup: None,
            ..entry.clone()
        };
        assert_eq!(
            serde_json::to_value(never.listed()).unwrap()["lastBackup"],
            serde_json::Value::Null
        );
        // The list keeps it.
        assert_eq!(serde_json::to_value(&entry).unwrap()["port"], 24680);
    }

    #[test]
    fn each_local_workspace_has_a_port_of_its_own_and_keeps_it() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("tutorial", None).unwrap();
        let b = r.create_local("blank", None).unwrap();
        let team = r.remember_team("https://infall.example.org").unwrap();
        let pa = a.port.expect("a port is chosen when the Workspace is made");
        let pb = b.port.unwrap();
        assert_ne!(pa, pb);
        assert!((MIN_PORT..MAX_PORT).contains(&pa));
        assert_eq!(team.port, None);
        // The same at every start, in another run of the app too.
        assert_eq!(registry(&d).port_for(&a.id), Ok(Some(pa)));
        assert_eq!(registry(&d).port_for(&a.id), Ok(Some(pa)));
        assert_eq!(r.port_for(&team.id), Ok(None));
        assert!(r.port_for("missing").is_err());
    }

    #[test]
    fn an_entry_without_a_port_or_sharing_one_is_given_its_own() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        let text = r#"{"workspaces":[
            {"id":"old","kind":"local","name":"Old","preset":"blank","address":null,"lastOpened":null},
            {"id":"first","kind":"local","name":"First","preset":"blank","address":null,"lastOpened":null,"port":25000},
            {"id":"second","kind":"local","name":"Second","preset":"blank","address":null,"lastOpened":null,"port":25000},
            {"id":"low","kind":"local","name":"Low","preset":"blank","address":null,"lastOpened":null,"port":80},
            {"id":"team","kind":"team","name":"T","preset":null,"address":"https://infall.example.org","lastOpened":null,"port":26000}
        ]}"#;
        fs::write(d.config.join("workspaces.json"), text).unwrap();
        let r = registry(&d);
        assert_eq!(r.get("first").unwrap().port, Some(25000));
        assert_eq!(r.get("second").unwrap().port, None);
        assert_eq!(r.get("low").unwrap().port, None);
        assert_eq!(r.get("team").unwrap().port, None);
        let mut ports = vec![25000];
        for id in ["old", "second", "low"] {
            let port = r.port_for(id).unwrap().unwrap();
            assert!(!ports.contains(&port), "{id} got {port} again");
            ports.push(port);
            assert_eq!(r.get(id).unwrap().port, Some(port));
        }
    }

    #[test]
    fn a_port_taken_now_or_by_another_entry_is_not_chosen() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = held.local_addr().unwrap().port();
        // Candidates in order: one below the range, one another entry has, one held by
        // this test (when it is in the range), then a free one.
        let free = loop {
            let p = candidates().next().unwrap();
            if p != busy && p != 21000 && std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
                break p;
            }
        };
        let chosen = choose_port(&[21000], [80, 21000, busy, free].into_iter());
        assert_eq!(chosen, Some(free));
        assert_eq!(choose_port(&[21000], [21000].into_iter()), None);
    }

    #[test]
    fn approvals_are_keyed_by_workspace_and_name_it() {
        let d = dirs();
        let r = registry(&d);
        let local = r.create_local("tutorial", None).unwrap();
        let team = r.remember_team("https://infall.example.org").unwrap();
        assert_eq!(local.approvals_key(), format!("local:{}", local.id));
        assert_eq!(local.approvals_name(), "Tutorial (on this computer)");
        // A Team Workspace keeps the key approvals had before: its origin.
        assert_eq!(team.approvals_key(), "https://infall.example.org");
        assert_eq!(team.approvals_name(), "https://infall.example.org");
    }

    #[test]
    fn team_workspaces_are_remembered_once_by_address() {
        let d = dirs();
        let r = registry(&d);
        let a = r.remember_team("https://infall.example.org/").unwrap();
        assert_eq!(a.kind, Kind::Team);
        assert_eq!(a.name, "infall.example.org");
        assert_eq!(a.address.as_deref(), Some("https://infall.example.org"));
        assert_eq!(a.preset, None);
        let again = r.remember_team("HTTPS://infall.example.org").unwrap();
        assert_eq!(again.id, a.id);
        let local = r.remember_team("http://localhost:8787").unwrap();
        assert_eq!(local.name, "localhost:8787");
        assert_eq!(r.list().unwrap().len(), 2);
        assert!(r.remember_team("http://evil.example").is_err());
    }

    #[test]
    fn an_outdated_server_is_said_once_for_each_pair_of_versions() {
        let d = dirs();
        let r = registry(&d);
        let team = r.remember_team("https://infall.example.org").unwrap();
        assert!(r.say_outdated_once(&team.id, "0.9.1/0.9.2"));
        assert!(!r.say_outdated_once(&team.id, "0.9.1/0.9.2"));
        // Not again in another run of the app; again once the app or the server is newer.
        let again = registry(&d);
        assert!(!again.say_outdated_once(&team.id, "0.9.1/0.9.2"));
        assert!(again.say_outdated_once(&team.id, "0.9.1/0.9.3"));
        assert!(again.say_outdated_once(&team.id, "0.9.2/0.9.3"));
        assert!(!again.say_outdated_once("missing", "0.9.1/0.9.2"));
    }

    #[test]
    fn the_last_backup_is_kept_in_the_list() {
        let d = dirs();
        let r = registry(&d);
        let local = r.create_local("blank", None).unwrap();
        let team = r.remember_team("https://infall.example.org").unwrap();
        assert_eq!(local.last_backup, None);
        r.set_last_backup(&local.id, Some(1_795_532_645_000))
            .unwrap();
        // A Team Workspace has no backups here.
        r.set_last_backup(&team.id, Some(5)).unwrap();
        assert!(r.set_last_backup("missing", Some(5)).is_err());
        // Read back by another run of the app.
        let again = registry(&d);
        assert_eq!(
            again.get(&local.id).unwrap().last_backup,
            Some(1_795_532_645_000)
        );
        assert_eq!(again.get(&team.id).unwrap().last_backup, None);
        let listed: Vec<_> = again.list().unwrap().iter().map(Entry::listed).collect();
        let local_listed = listed.iter().find(|l| l.id == local.id).unwrap();
        assert_eq!(local_listed.last_backup, Some(1_795_532_645_000));
        // Every other field survives the round trip too.
        let mut expected = local.clone();
        expected.last_backup = Some(1_795_532_645_000);
        assert_eq!(again.get(&local.id).unwrap(), expected);
        r.set_last_backup(&local.id, None).unwrap();
        assert_eq!(registry(&d).get(&local.id).unwrap().last_backup, None);

        // Nonsense written by hand is dropped, the entry kept.
        fs::write(
            d.config.join("workspaces.json"),
            r#"{"workspaces":[
                {"id":"a","kind":"local","name":"A","preset":"blank","address":null,"lastOpened":null,"lastBackup":-3},
                {"id":"b","kind":"team","name":"B","preset":null,"address":"https://infall.example.org","lastOpened":null,"lastBackup":9},
                {"id":"c","kind":"local","name":"C","preset":"blank","address":null,"lastOpened":null,"lastBackup":"soon"}
            ]}"#,
        )
        .unwrap();
        let r = registry(&d);
        assert_eq!(r.get("a").unwrap().last_backup, None);
        assert_eq!(r.get("b").unwrap().last_backup, None);
        assert!(r.get("c").is_err());
    }

    #[test]
    fn the_backups_are_inside_the_workspaces_folder() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("blank", None).unwrap();
        assert_eq!(r.backups_dir(&a.id), r.local_dir(&a.id).join("backups"));
        assert_eq!(r.db_path(&a.id).parent().unwrap(), r.local_dir(&a.id));
    }

    #[test]
    fn an_imported_workspace_is_named_after_its_file_made_unique() {
        let d = dirs();
        let r = registry(&d);
        r.create_local("blank", Some("Thesis")).unwrap();
        let copy = |db: &Path| -> Result<Option<String>, String> {
            fs::write(db, "imported").unwrap();
            Ok(Some("literature-review".to_owned()))
        };
        let a = r.import_local("Thesis", copy).unwrap();
        let b = r.import_local("Thesis", copy).unwrap();
        let c = r.import_local("Field notes", |_| Ok(None)).unwrap();
        let e = r
            .import_local("", |_| Ok(Some("chess".to_owned())))
            .unwrap();
        assert_eq!(a.name, "Thesis 2");
        assert_eq!(b.name, "Thesis 3");
        assert_eq!(c.name, "Field notes");
        assert_eq!(e.name, "Imported workspace");
        assert_eq!(a.kind, Kind::Local);
        assert_eq!(a.preset.as_deref(), Some("literature-review"));
        assert_eq!(c.preset, None);
        // A Preset this version does not know is not kept.
        assert_eq!(e.preset, None);
        assert!(a.port.is_some());
        assert_ne!(a.port, b.port);
        assert_eq!(fs::read_to_string(r.db_path(&a.id)).unwrap(), "imported");
        assert_eq!(r.list().unwrap()[0].id, e.id);
        assert_eq!(r.list().unwrap().len(), 5);
        // The import was given a path inside the new Workspace's own directory.
        let mut given = None;
        let f = r
            .import_local("Where", |db| {
                given = Some(db.to_owned());
                Ok(None)
            })
            .unwrap();
        assert_eq!(given, Some(r.db_path(&f.id)));
    }

    #[test]
    fn a_database_called_workspace_is_imported_as_a_recovered_workspace_made_unique() {
        let d = dirs();
        let r = registry(&d);
        let a = r.import_local("workspace", |_| Ok(None)).unwrap();
        let b = r.import_local("workspace", |_| Ok(None)).unwrap();
        let c = r.import_local("Workspace", |_| Ok(None)).unwrap();
        let e = r.import_local("Thesis backup", |_| Ok(None)).unwrap();
        assert_eq!(a.name, "Recovered workspace");
        assert_eq!(b.name, "Recovered workspace 2");
        assert_eq!(c.name, "Recovered workspace 3");
        assert_eq!(e.name, "Thesis backup");
    }

    #[test]
    fn a_failed_import_leaves_nothing_behind() {
        let d = dirs();
        let r = registry(&d);
        let mut dir = None;
        let failed = r.import_local("Broken", |db| {
            dir = db.parent().map(Path::to_owned);
            fs::write(db, "half").unwrap();
            Err("This is not a Workspace file.".to_owned())
        });
        assert_eq!(failed, Err("This is not a Workspace file.".to_owned()));
        assert!(r.list().unwrap().is_empty());
        assert!(!dir.unwrap().exists());
        // And the name is free for the next try.
        assert_eq!(
            r.import_local("Broken", |_| Ok(None)).unwrap().name,
            "Broken"
        );
    }

    #[test]
    fn renamed() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("blank", None).unwrap();
        r.rename(&a.id, " Notes ").unwrap();
        assert_eq!(r.get(&a.id).unwrap().name, "Notes");
        assert!(r.rename(&a.id, "").is_err());
        assert_eq!(
            r.rename("missing", "x"),
            Err("That workspace is no longer in the list.".to_owned())
        );
    }

    #[test]
    fn removing_a_local_workspace_deletes_its_files() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("blank", None).unwrap();
        let b = r.create_local("blank", None).unwrap();
        let db = r.db_path(&a.id);
        for file in [
            "workspace.sqlite",
            "workspace.sqlite-wal",
            "workspace.sqlite-shm",
            "secret.key",
        ] {
            fs::write(db.with_file_name(file), "x").unwrap();
        }
        // The server keeps its secret key beside the database: inside the directory that
        // removing deletes.
        let key = infall_server::local::secret_key_path(&db);
        assert_eq!(key.parent(), db.parent());
        fs::write(&key, "x").unwrap();
        // Its backups go with it.
        let backups = r.backups_dir(&a.id);
        fs::create_dir_all(&backups).unwrap();
        fs::write(backups.join(crate::portable::backup_name(0)), "x").unwrap();
        r.remove(&a.id).unwrap();
        assert!(!backups.exists());
        assert!(!db.parent().unwrap().exists());
        assert!(!key.exists());
        assert!(r.get(&a.id).is_err());
        assert!(r.db_path(&b.id).parent().unwrap().is_dir());
        // A directory already gone is no reason to keep the entry.
        fs::remove_dir_all(r.db_path(&b.id).parent().unwrap()).unwrap();
        r.remove(&b.id).unwrap();
        assert!(r.list().unwrap().is_empty());
    }

    #[test]
    fn removing_a_team_workspace_only_forgets_it() {
        let d = dirs();
        let r = registry(&d);
        let local = r.create_local("blank", None).unwrap();
        let team = r.remember_team("https://infall.example.org").unwrap();
        r.remove(&team.id).unwrap();
        assert_eq!(r.list().unwrap().len(), 1);
        assert!(r.db_path(&local.id).parent().unwrap().is_dir());
    }

    #[test]
    fn open_next_is_asked_once() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("tutorial", None).unwrap();
        r.set_open_next(&a.id).unwrap();
        // Another Registry on the same directories: what the restarted app sees.
        let after_restart = registry(&d);
        assert_eq!(
            after_restart.take_open_next().unwrap().map(|e| e.id),
            Some(a.id.clone())
        );
        assert!(after_restart.take_open_next().unwrap().is_none());
        assert!(r.set_open_next("missing").is_err());
        // Removing the Workspace forgets it as the next one too.
        r.set_open_next(&a.id).unwrap();
        r.remove(&a.id).unwrap();
        assert!(r.take_open_next().unwrap().is_none());
    }

    #[test]
    fn an_earlier_versions_address_becomes_a_team_workspace() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        fs::write(
            d.config.join("config.json"),
            r#"{"server":"https://infall.example.org"}"#,
        )
        .unwrap();
        let list = registry(&d).list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, Kind::Team);
        assert_eq!(
            list[0].address.as_deref(),
            Some("https://infall.example.org")
        );
        assert_eq!(list[0].name, "infall.example.org");
        // Kept: the same id every time, and removing it does not bring it back.
        assert!(d.config.join("workspaces.json").exists());
        let id = list[0].id.clone();
        assert_eq!(registry(&d).list().unwrap()[0].id, id);
        registry(&d).remove(&id).unwrap();
        assert!(registry(&d).list().unwrap().is_empty());
    }

    #[test]
    fn an_unacceptable_earlier_address_is_not_migrated() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        for text in ["", "nope", r#"{"server":"http://evil.example"}"#] {
            fs::write(d.config.join("config.json"), text).unwrap();
            assert!(registry(&d).list().unwrap().is_empty(), "{text}");
        }
    }

    #[test]
    fn a_hand_damaged_file_keeps_what_still_makes_sense() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        let text = r#"{
          "workspaces": [
            {"id":"good","kind":"local","name":"Kept","preset":"tutorial","address":null,"lastOpened":3},
            {"id":"good","kind":"local","name":"Duplicate","preset":"blank","address":null,"lastOpened":null},
            {"id":"../../etc","kind":"local","name":"Escape","preset":"blank","address":null,"lastOpened":null},
            {"id":"BIG","kind":"local","name":"Upper","preset":"blank","address":null,"lastOpened":null},
            {"id":"nameless","kind":"local","name":"  ","preset":"blank","address":null,"lastOpened":null},
            {"id":"odd-preset","kind":"local","name":"Odd","preset":"chess","address":"https://x.example","lastOpened":-4},
            {"id":"bad-team","kind":"team","name":"Evil","preset":null,"address":"http://evil.example","lastOpened":null},
            {"id":"no-address","kind":"team","name":"None","preset":null,"address":null,"lastOpened":null},
            {"id":"team","kind":"team","name":"Team","preset":"blank","address":"https://infall.example.org/","lastOpened":1},
            {"id":"strange","kind":"cloud","name":"Cloud"},
            42,
            "text"
          ],
          "openNext": "../../etc"
        }"#;
        fs::write(d.config.join("workspaces.json"), text).unwrap();
        let r = registry(&d);
        let list = r.list().unwrap();
        let ids: Vec<_> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["good", "team", "odd-preset"]);
        assert_eq!(list[0].name, "Kept");
        assert_eq!(
            list[1].address.as_deref(),
            Some("https://infall.example.org")
        );
        assert_eq!(list[1].preset, None);
        assert_eq!(list[2].preset, None);
        assert_eq!(list[2].address, None);
        assert_eq!(list[2].last_opened, None);
        assert!(r.take_open_next().unwrap().is_none());
    }

    #[test]
    fn a_file_that_is_not_json_is_kept_aside_and_started_over() {
        for text in ["", "not json", "[1,2]", "{\"workspaces\": [", "null"] {
            let d = dirs();
            fs::create_dir_all(&d.config).unwrap();
            fs::write(d.config.join("workspaces.json"), text).unwrap();
            let r = registry(&d);
            assert!(r.list().unwrap().is_empty(), "{text:?}");
            r.create_local("blank", None).unwrap();
            assert_eq!(r.list().unwrap().len(), 1, "{text:?}");
            assert_eq!(
                fs::read_to_string(d.config.join("workspaces.json.damaged")).unwrap(),
                text
            );
        }
        // Valid JSON without a list is an empty list, not damage.
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        fs::write(d.config.join("workspaces.json"), "{}").unwrap();
        assert!(registry(&d).list().unwrap().is_empty());
    }

    // ---- a list that cannot be read, or is damaged --------------------------------------

    /// What is in the config folder, by name.
    fn config_files(d: &Dirs) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&d.config)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// A Local Workspace's folder as the app leaves it, with a database in it.
    fn folder(root: &Path, id: &str) -> PathBuf {
        let dir = root.join(LOCAL_DIR).join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(DB_FILE), "db").unwrap();
        dir
    }

    #[test]
    fn a_list_that_cannot_be_read_is_an_error_and_nothing_is_written() {
        let d = dirs();
        let r = registry(&d);
        let (local, move_) = moving(&r, b"data");
        let list = d.config.join(FILE);
        let text = fs::read(&list).unwrap();
        // Something at its place that cannot be read as a file, on every system.
        let aside = d.config.join("the real list");
        fs::rename(&list, &aside).unwrap();
        fs::create_dir(&list).unwrap();
        let before = config_files(&d);

        let said = r.list().unwrap_err();
        assert!(said.starts_with("The list of your workspaces could not be read."));
        assert!(said.contains(&list.display().to_string()), "{said}");
        // Everything that would read it, and everything that would write it.
        assert_eq!(r.get(&local.id).unwrap_err(), said);
        assert_eq!(r.take_open_next().unwrap_err(), said);
        assert_eq!(r.create_local("blank", None).unwrap_err(), said);
        assert_eq!(r.remove(&local.id).unwrap_err(), said);
        assert_eq!(r.opened(&local.id, 5).unwrap_err(), said);
        assert_eq!(r.move_done(SERVER, true, false, T0).unwrap_err(), said);
        r.prune_moves(T0 + 2 * MOVE_KEEPS_MS);
        r.sweep_moves();
        assert_eq!(config_files(&d), before);
        assert!(r.local_dir(&local.id).is_dir());
        assert!(r.move_file_path(&move_).is_file(), "a move's file stays");
        assert_eq!(r.take_notice(), None);

        // Once it can be read, all of it is there.
        fs::remove_dir(&list).unwrap();
        fs::rename(&aside, &list).unwrap();
        assert_eq!(fs::read(&list).unwrap(), text);
        assert_eq!(r.get(&local.id).unwrap(), local);
        assert_eq!(waiting(&r, SERVER, T0), Some(move_));
    }

    #[cfg(unix)]
    #[test]
    fn a_list_this_user_may_not_read_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let d = dirs();
        let r = registry(&d);
        r.create_local("blank", Some("Thesis")).unwrap();
        let list = d.config.join(FILE);
        let mode = |m| fs::set_permissions(&list, fs::Permissions::from_mode(m)).unwrap();
        mode(0o000);
        if fs::read(&list).is_ok() {
            println!("SKIPPED: this user may read everything");
            return;
        }
        assert!(r.take_open_next().is_err());
        assert!(r.create_local("blank", None).is_err());
        assert_eq!(config_files(&d), [FILE]);
        mode(0o600);
        assert_eq!(r.list().unwrap()[0].name, "Thesis");
    }

    /// Makes the list unreadable, as another program that holds it does, until the answer is
    /// called. The list is never missing meanwhile.
    #[cfg(unix)]
    fn hold(list: PathBuf) -> impl FnOnce() + Send {
        let aside = list.with_file_name("aside");
        fs::rename(&list, &aside).unwrap();
        std::os::unix::fs::symlink(&list, &list).unwrap();
        move || fs::rename(&aside, &list).unwrap()
    }
    #[cfg(windows)]
    fn hold(list: PathBuf) -> impl FnOnce() + Send {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(list);
        let held = held.unwrap();
        move || drop(held)
    }

    #[test]
    fn a_list_held_for_a_moment_is_read_all_the_same() {
        let d = dirs();
        let r = registry(&d);
        let a = r.create_local("blank", None).unwrap();
        let list = d.config.join(FILE);
        let release = hold(list.clone());
        assert!(fs::read(&list).is_err());
        let held = std::thread::spawn(move || {
            std::thread::sleep(READ_AGAIN_EVERY * 3);
            release();
        });
        assert_eq!(r.list().unwrap()[0].id, a.id);
        held.join().unwrap();
        assert_eq!(config_files(&d), [FILE]);
    }

    #[test]
    fn a_damaged_list_lists_the_folders_that_are_there_and_says_where_it_is() {
        for text in [
            &b""[..],
            b"\0\0\0\0\0\0\0\0",
            b"not json",
            b"[1,2]",
            b"\xff\xfe{}",
            b"{\"workspaces\": 5}",
        ] {
            let d = dirs();
            folder(&d.data, "aaa");
            folder(&d.data, "bbb");
            // Not Workspaces: no database, a name no id has, a file.
            fs::create_dir_all(d.data.join(LOCAL_DIR).join("empty")).unwrap();
            folder(&d.data, "Not An Id");
            fs::write(d.data.join(LOCAL_DIR).join("file"), "").unwrap();
            // One whose folder an earlier version's data folder still has.
            let old = d._tmp.path().join("old");
            folder(&old, "ccc");
            fs::create_dir_all(&d.config).unwrap();
            fs::write(d.config.join(FILE), text).unwrap();

            let r = Registry::with_legacy(d.config.clone(), d.data.clone(), vec![old]);
            // What every start asks first.
            assert_eq!(r.take_open_next(), Ok(None));
            let mut list = r.list().unwrap();
            list.sort_by(|a, b| a.id.cmp(&b.id));
            let ids: Vec<_> = list.iter().map(|e| e.id.as_str()).collect();
            assert_eq!(ids, ["aaa", "bbb", "ccc"], "{text:?}");
            let mut names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
            names.sort();
            assert_eq!(
                names,
                [
                    "Recovered workspace",
                    "Recovered workspace 2",
                    "Recovered workspace 3"
                ]
            );
            assert!(list.iter().all(|e| e.kind == Kind::Local && !e.read_only()));
            // When its database last changed: what tells three plain names apart.
            assert!(
                list.iter()
                    .all(|e| e.last_opened.is_some_and(|t| t > T0 / 2))
            );
            assert_eq!(fs::read_to_string(r.db_path("ccc")).unwrap(), "db");

            // The damaged file is kept, and the person is told, once.
            let kept = d.config.join("workspaces.json.damaged");
            assert_eq!(fs::read(&kept).unwrap(), text);
            let notice = r.take_notice().unwrap();
            assert!(notice.contains("3 workspaces on this computer"), "{notice}");
            assert!(notice.contains(&kept.display().to_string()), "{notice}");
            assert_eq!(r.take_notice(), None);
            // Another run of the app finds an ordinary list.
            let again = registry(&d);
            assert_eq!(again.list().unwrap().len(), 3);
            assert_eq!(again.take_notice(), None);
        }
    }

    /// Damages the list so that nothing in it can be read.
    fn lose_the_list(d: &Dirs) {
        fs::write(d.config.join(FILE), "damaged").unwrap();
    }

    fn marker(d: &Dirs, id: &str) -> PathBuf {
        d.data.join(LOCAL_DIR).join(id).join(MOVED_FILE)
    }

    #[test]
    fn a_moved_copy_stays_read_only_when_the_list_is_lost() {
        let d = dirs();
        let r = registry(&d);
        let (moved, _) = moving(&r, b"data");
        let plain = r.create_local("blank", None).unwrap();
        for e in [&moved, &plain] {
            fs::write(r.db_path(&e.id), "db").unwrap();
        }
        r.finish_move(SERVER).unwrap();
        assert_eq!(
            fs::read_to_string(marker(&d, &moved.id)).unwrap(),
            format!("{SERVER}\n")
        );
        assert!(!marker(&d, &plain.id).exists());

        lose_the_list(&d);
        let found = registry(&d);
        assert_eq!(found.list().unwrap().len(), 2);
        let again = found.get(&moved.id).unwrap();
        assert_eq!(again.moved_to.as_deref(), Some(SERVER));
        assert!(again.read_only());
        assert!(again.name.starts_with("Recovered workspace"));
        assert!(!found.get(&plain.id).unwrap().read_only());
        // Removing it takes its note along: another Workspace there would not be moved.
        found.remove(&moved.id).unwrap();
        assert!(!marker(&d, &moved.id).parent().unwrap().exists());
    }

    #[test]
    fn a_copy_moved_by_an_earlier_version_gets_its_note_at_the_start() {
        let d = dirs();
        let r = registry(&d);
        let (moved, _) = moving(&r, b"data");
        let plain = r.create_local("blank", None).unwrap();
        r.finish_move(SERVER).unwrap();
        fs::remove_file(marker(&d, &moved.id)).unwrap();
        let list = fs::read(d.config.join(FILE)).unwrap();

        let r = registry(&d);
        r.write_notes();
        assert_eq!(
            fs::read_to_string(marker(&d, &moved.id)).unwrap(),
            format!("{SERVER}\n")
        );
        assert!(!marker(&d, &plain.id).exists());
        assert_eq!(fs::read(d.config.join(FILE)).unwrap(), list, "nothing else");
        // A Workspace whose folder is gone gets none back.
        fs::remove_dir_all(d.data.join(LOCAL_DIR)).unwrap();
        r.write_notes();
        assert!(!d.data.join(LOCAL_DIR).exists());
    }

    #[test]
    fn a_copy_that_says_it_was_moved_is_believed_over_the_list() {
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        // The app ended between the two, or the list was put back from an old copy.
        fs::write(marker(&d, &local.id), format!("{SERVER}\n")).unwrap();
        for r in [&r, &registry(&d)] {
            assert_eq!(r.get(&local.id).unwrap().moved_to.as_deref(), Some(SERVER));
            assert!(r.to_open(&local.id).unwrap().read_only());
            assert!(r.list().unwrap().iter().any(|e| e.read_only()));
        }
        // What is moved is not moved again.
        assert!(waiting(&r, SERVER, T0).is_none());
        assert!(!r.move_file_path(&pending).exists());
        // It says less than that, but it is there: moved, to nobody knows where.
        for text in [
            &b""[..],
            b"\xff\xfe",
            b"javascript:alert(1)",
            b"https://a.example/x?y",
        ] {
            fs::write(marker(&d, &local.id), text).unwrap();
            let entry = registry(&d).get(&local.id).unwrap();
            assert!(entry.read_only(), "{text:?}");
        }
        // The other way round the list is right: a copy is not made writable by a lost note.
        registry(&d).rename(&local.id, "Kept").unwrap();
        fs::remove_file(marker(&d, &local.id)).unwrap();
        assert!(registry(&d).get(&local.id).unwrap().read_only());
        // Never a Team Workspace.
        let team = r.remember_team(SERVER).unwrap();
        fs::create_dir_all(marker(&d, &team.id).parent().unwrap()).unwrap();
        fs::write(marker(&d, &team.id), SERVER).unwrap();
        assert_eq!(r.get(&team.id).unwrap().moved_to, None);
    }

    fn sent_note(d: &Dirs, id: &str) -> PathBuf {
        d.data.join(LOCAL_DIR).join(id).join(SENT_FILE)
    }

    /// A Local Workspace whose file was sent to [`SERVER`] and not answered for.
    fn sent(r: &Registry) -> (Entry, PendingMove) {
        let (local, pending) = moving(r, b"data");
        fs::write(r.db_path(&local.id), "db").unwrap();
        r.news(&pending, News::Going).unwrap();
        r.news(&pending, News::Whole).unwrap();
        (local, pending)
    }

    #[test]
    fn a_copy_that_was_sent_does_not_open_when_the_list_is_lost() {
        let d = dirs();
        let r = registry(&d);
        let (local, _) = sent(&r);
        let note = fs::read_to_string(sent_note(&d, &local.id)).unwrap();
        assert_eq!(note, format!("{SERVER}\n"));

        lose_the_list(&d);
        let r = registry(&d);
        let said = r.to_open(&local.id).unwrap_err();
        assert!(said.contains("team.example.org"), "{said}");
        assert!(
            !r.get(&local.id).unwrap().read_only(),
            "not known to be moved"
        );
        assert_eq!(r.move_waiting(&local.id), Ok(Some(SERVER.to_owned())));
        // So that the person can find out: its server is listed again, and the page there is
        // told as before.
        let list = r.list().unwrap();
        let team = list.iter().find(|e| e.kind == Kind::Team).unwrap();
        assert_eq!(team.address.as_deref(), Some(SERVER));
        assert_eq!(list.len(), 2);
        let told = r.handover(SERVER, T0).unwrap().unwrap();
        assert_eq!(
            (told.name.as_str(), told.sent),
            ("Recovered workspace", true)
        );
        assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
        for r in [&r, &registry(&d)] {
            assert!(r.to_open(&local.id).is_err());
        }
        // Then it is what it turns out to be.
        assert_eq!(r.move_done(SERVER, true, false, T0), Ok(true));
        assert!(r.to_open(&local.id).unwrap().read_only());
        assert!(!sent_note(&d, &local.id).exists());
        assert!(marker(&d, &local.id).exists());
    }

    #[test]
    fn a_sent_copy_that_is_cancelled_or_refused_has_no_note_left() {
        for refused in [false, true] {
            let d = dirs();
            let r = registry(&d);
            let (local, pending) = sent(&r);
            assert!(sent_note(&d, &local.id).exists());
            match refused {
                true => r.news(&pending, News::NotThere).unwrap(),
                false => r.cancel_move_of(&local.id).unwrap(),
            }
            assert!(!sent_note(&d, &local.id).exists());
            assert!(r.to_open(&local.id).is_ok());
            lose_the_list(&d);
            assert!(registry(&d).to_open(&local.id).is_ok());
        }
        // Recovered, and cancelled then.
        let d = dirs();
        let (local, _) = sent(&registry(&d));
        lose_the_list(&d);
        let r = registry(&d);
        assert!(r.to_open(&local.id).is_err());
        r.cancel_move_of(&local.id).unwrap();
        for r in [&r, &registry(&d)] {
            assert!(!r.to_open(&local.id).unwrap().read_only());
        }
    }

    #[test]
    fn nothing_that_did_not_go_leaves_a_note_that_it_was_sent() {
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        fs::write(r.db_path(&local.id), "db").unwrap();
        // The list cannot be saved: something is where it is written first.
        let in_the_way = d.config.join(format!("{FILE}.tmp"));
        fs::create_dir(&in_the_way).unwrap();
        for tries in 0..2 {
            assert!(r.news(&pending, News::Going).is_err(), "so nothing goes");
            assert!(!sent_note(&d, &local.id).exists(), "{tries}");
            assert!(r.give_move_file(SERVER, T0, true).is_err());
            assert!(!sent_note(&d, &local.id).exists(), "{tries}");
        }
        for r in [&r, &registry(&d)] {
            assert!(r.to_open(&local.id).is_ok());
        }
        fs::remove_dir(&in_the_way).unwrap();
        // What was sent before stays sent, whether or not the next one goes.
        r.news(&pending, News::Going).unwrap();
        let sent = r.pending_move(SERVER, T0).unwrap().unwrap();
        fs::create_dir(&in_the_way).unwrap();
        for news in [News::Going, News::Whole] {
            assert!(r.news(&sent, news).is_err());
            assert!(sent_note(&d, &local.id).exists());
        }
        assert!(registry(&d).to_open(&local.id).is_err());
    }

    #[test]
    fn a_copy_that_says_it_was_sent_is_believed_over_the_list() {
        let d = dirs();
        let r = registry(&d);
        let local = r.create_local("blank", Some("Thesis")).unwrap();
        let without_a_move = fs::read(d.config.join(FILE)).unwrap();
        r.remember_team(SERVER).unwrap();
        let (file, path) = r.new_move_file().unwrap();
        fs::write(path, "data").unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0, None)
            .unwrap();
        let waiting = fs::read(d.config.join(FILE)).unwrap();
        let pending = r.pending_move(SERVER, T0).unwrap().unwrap();
        r.news(&pending, News::Going).unwrap();
        // An old copy of the list, put back.
        for list in [waiting, without_a_move] {
            fs::write(d.config.join(FILE), list).unwrap();
            let r = registry(&d);
            for _ in 0..2 {
                assert!(r.to_open(&local.id).is_err());
                assert!(r.handover(SERVER, T0).unwrap().unwrap().sent);
                assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
            }
        }
    }

    #[test]
    fn a_note_that_does_not_say_where_it_was_sent_holds_the_copy_all_the_same() {
        for text in [&b""[..], b"\xff\xfe", b"javascript:alert(1)"] {
            let d = dirs();
            let r = registry(&d);
            let local = r.create_local("blank", Some("Thesis")).unwrap();
            fs::write(sent_note(&d, &local.id), text).unwrap();
            for r in [&r, &registry(&d)] {
                let said = r.to_open(&local.id).unwrap_err();
                assert!(
                    said.contains("“Thesis” was sent to a Team server"),
                    "{said}"
                );
                // The start screen's own steps change nothing about that.
                r.prune_moves(T0);
                r.sweep_moves();
                r.write_notes();
                assert!(r.to_open(&local.id).is_err());
                assert_eq!(r.list().unwrap().len(), 1, "no server is made up");
            }
            r.cancel_move_of(&local.id).unwrap();
            assert!(registry(&d).to_open(&local.id).is_ok());
        }
    }

    #[test]
    fn a_move_sent_by_an_earlier_version_gets_its_note_at_the_start() {
        let d = dirs();
        let r = registry(&d);
        let (local, _) = sent(&r);
        let _ = fs::remove_file(sent_note(&d, &local.id));
        assert!(r.to_open(&local.id).is_err(), "the list says it too");
        registry(&d).write_notes();
        assert!(sent_note(&d, &local.id).exists());
        // Moved in the end: an old note does not matter.
        r.finish_move(SERVER).unwrap();
        fs::write(sent_note(&d, &local.id), SERVER).unwrap();
        assert!(registry(&d).to_open(&local.id).unwrap().read_only());
        assert_eq!(registry(&d).move_waiting(&local.id), Ok(None));
    }

    #[test]
    fn what_a_page_takes_is_noted_too_and_that_page_may_say_that_it_is_not_there() {
        let d = dirs();
        let r = registry(&d);
        let (local, _) = moving(&r, b"data");
        r.give_move_file(SERVER, T0, true).unwrap();
        assert!(sent_note(&d, &local.id).exists());
        assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
        assert!(!sent_note(&d, &local.id).exists());
        assert!(r.to_open(&local.id).is_ok());
    }

    /// Not being able to look is not being told that it was moved: that would stay in the list.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_looked_in_does_not_make_its_workspace_moved() {
        use std::os::unix::fs::PermissionsExt;
        let d = dirs();
        let r = registry(&d);
        let local = r.create_local("blank", None).unwrap();
        let dir = r.local_dir(&local.id);
        let allow = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        let seen = r.rename(&local.id, "Kept").and_then(|()| r.get(&local.id));
        allow(0o700);
        assert_eq!(seen.unwrap().moved_to, None);
        // A note that cannot be read is one all the same, and says where to once it can.
        fs::write(marker(&d, &local.id), SERVER).unwrap();
        let allow = |mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(marker(&d, &local.id), mode).unwrap();
        };
        allow(0o000);
        r.rename(&local.id, "Moved").unwrap();
        let unread = r.get(&local.id).unwrap();
        allow(0o600);
        assert!(unread.read_only());
        assert_eq!(r.get(&local.id).unwrap().moved_to.as_deref(), Some(SERVER));
    }

    /// With real databases: the Preset is in them, where the server put it.
    #[test]
    fn a_recovered_workspace_has_the_preset_it_was_made_from() {
        use infall_server::local::{LocalOptions, Preset, start_local};
        let d = dirs();
        let r = registry(&d);
        let web = d._tmp.path().join("web");
        fs::create_dir_all(&web).unwrap();
        fs::write(web.join("index.html"), "<!doctype html>").unwrap();
        let mut made = Vec::new();
        for preset in ["tutorial", "literature-review"] {
            let entry = r.create_local(preset, None).unwrap();
            let options = LocalOptions {
                db: r.db_path(&entry.id),
                web_dir: web.clone(),
                preset: Preset::from_id(preset).unwrap(),
                member_name: "Ada".to_owned(),
                port: None,
                read_only: false,
                moved_to: None,
            };
            tauri::async_runtime::block_on(async {
                start_local(options).await.unwrap().stop().await;
            });
            made.push((entry.id, preset));
        }
        folder(&d.data, "aaa");
        lose_the_list(&d);
        let r = registry(&d);
        for (id, preset) in &made {
            assert_eq!(r.get(id).unwrap().preset.as_deref(), Some(*preset));
        }
        // What is no database it can read has none, and is listed all the same.
        assert_eq!(r.get("aaa").unwrap().preset, None);
        // Looking changed nothing in their folders.
        let beside = fs::read_dir(r.local_dir(&made[0].0)).unwrap();
        let names: Vec<_> = beside.map(|e| e.unwrap().file_name()).collect();
        assert!(
            !names.iter().any(|n| n.to_string_lossy().ends_with("-wal")),
            "{names:?}"
        );
    }

    #[test]
    fn a_list_cut_short_keeps_the_entries_that_are_whole() {
        let d = dirs();
        let r = registry(&d);
        r.remember_team(SERVER).unwrap();
        let cut = r.create_local("blank", Some("Cut")).unwrap();
        let (moved, _) = moving(&r, b"data");
        r.finish_move(SERVER).unwrap();
        let whole = r.create_local("tutorial", Some("Whole")).unwrap();
        for e in [&cut, &moved, &whole] {
            fs::write(r.db_path(&e.id), "db").unwrap();
        }
        // Newest first in the file: Whole, Thesis (moved), Cut, the Team Workspace.
        let list = d.config.join(FILE);
        let text = fs::read_to_string(&list).unwrap();
        let at = text.find("\"Cut\"").unwrap();
        fs::write(&list, &text[..at]).unwrap();

        let found = r.list().unwrap();
        assert_eq!(r.get(&whole.id).unwrap(), whole);
        // Moved to a Team server stays moved: its copy here is not made writable.
        assert_eq!(r.get(&moved.id).unwrap().name, "Thesis");
        assert!(r.get(&moved.id).unwrap().read_only());
        assert_eq!(r.get(&cut.id).unwrap().name, "Recovered workspace");
        assert_eq!(found.len(), 3);
        let notice = r.take_notice().unwrap();
        assert!(
            notice.contains("One workspace on this computer"),
            "{notice}"
        );
        assert_eq!(
            fs::read_to_string(d.config.join("workspaces.json.damaged")).unwrap(),
            text[..at]
        );
    }

    #[test]
    fn an_entry_that_makes_no_sense_does_not_hide_its_workspace() {
        let d = dirs();
        folder(&d.data, "nameless");
        fs::create_dir_all(&d.config).unwrap();
        let text = r#"{"workspaces":[
            {"id":"nameless","kind":"local","name":"  ","preset":"blank","address":null,"lastOpened":null},
            {"id":"good","kind":"local","name":"Kept","preset":"blank","address":null,"lastOpened":3}
        ]}"#;
        fs::write(d.config.join(FILE), text).unwrap();
        let r = registry(&d);
        assert_eq!(r.list().unwrap().len(), 2);
        assert_eq!(r.get("good").unwrap().name, "Kept");
        assert_eq!(r.get("nameless").unwrap().name, "Recovered workspace");
        assert_eq!(
            fs::read_to_string(d.config.join("workspaces.json.damaged")).unwrap(),
            text
        );
    }

    #[test]
    fn a_damaged_list_never_takes_an_earlier_ones_place() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        let list = d.config.join(FILE);
        for text in ["first", "second", "third", "second"] {
            fs::write(&list, text).unwrap();
            assert_eq!(registry(&d).take_open_next(), Ok(None));
        }
        let kept = |name: &str| fs::read_to_string(d.config.join(name)).unwrap();
        assert_eq!(kept("workspaces.json.damaged"), "first");
        assert_eq!(kept("workspaces.json.damaged-2"), "second");
        assert_eq!(kept("workspaces.json.damaged-3"), "third");
        // The same damage again is not kept twice.
        assert_eq!(config_files(&d).len(), 4);
    }

    #[test]
    fn a_damaged_list_that_cannot_be_kept_aside_stays_where_it_is() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        let list = d.config.join(FILE);
        fs::write(&list, "damaged").unwrap();
        // Every name it could be kept under is taken by something that is not a file.
        for name in aside_names() {
            fs::create_dir(d.config.join(name)).unwrap();
        }
        let r = registry(&d);
        assert!(r.list().is_err());
        assert!(r.create_local("blank", None).is_err());
        assert_eq!(fs::read_to_string(&list).unwrap(), "damaged");
    }

    // ---- moves (docs/specs/team-move.md) ----------------------------------------------

    const T0: i64 = 1_795_600_000_000;
    const SERVER: &str = "https://team.example.org";

    fn waiting(r: &Registry, origin: &str, now: i64) -> Option<PendingMove> {
        r.pending_move(origin, now).unwrap()
    }

    /// A Local Workspace, a remembered Team Workspace, and a pending move between them with
    /// a file of `bytes`.
    fn moving(r: &Registry, bytes: &[u8]) -> (Entry, PendingMove) {
        let local = r.create_local("tutorial", Some("Thesis")).unwrap();
        r.remember_team(SERVER).unwrap();
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, bytes).unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0, None)
            .unwrap();
        let pending = waiting(r, SERVER, T0).unwrap();
        (local, pending)
    }

    #[test]
    fn a_pending_move_is_kept_and_told_to_its_server_only() {
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"0123456789");
        assert_eq!(pending.id, local.id);
        assert_eq!(pending.origin, SERVER);
        assert_eq!(pending.at, T0);
        let path = r.move_file_path(&pending);
        assert!(path.starts_with(r.moves_dir()) && path.starts_with(&d.data));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(r.moves_dir()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        // Its name and size, for the page of that server; for any other, nothing.
        assert_eq!(
            r.handover(SERVER, T0 + 1).unwrap(),
            Some(Handover {
                name: "Thesis".to_owned(),
                size: 10,
                sent: false
            })
        );
        // As the bridge script reads it.
        let told = serde_json::to_value(r.handover(SERVER, T0).unwrap()).unwrap();
        assert_eq!(
            told,
            serde_json::json!({"name":"Thesis","size":10,"sent":false})
        );
        r.rename(&local.id, "Thesis, final").unwrap();
        assert_eq!(
            r.handover(SERVER, T0).unwrap().unwrap().name,
            "Thesis, final"
        );
        for other in [
            "https://evil.example",
            "https://team.example.org:8443",
            "http://team.example.org",
            "https://team.example.org.evil.example",
            "",
        ] {
            assert_eq!(r.handover(other, T0).unwrap(), None, "{other}");
            assert!(waiting(&r, other, T0).is_none(), "{other}");
        }
        // Read back by another run of the app.
        assert_eq!(waiting(&registry(&d), SERVER, T0), Some(pending));
        // The start screen is not told about it, and the Workspace is not moved yet.
        assert_eq!(r.get(&local.id).unwrap().moved_to, None);
        assert!(!r.get(&local.id).unwrap().read_only());
    }

    #[test]
    fn a_finished_move_marks_the_workspace_and_deletes_its_file() {
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        let path = r.move_file_path(&pending);
        r.finish_move(SERVER).unwrap();
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert_eq!(r.handover(SERVER, T0).unwrap(), None);
        let moved = registry(&d).get(&local.id).unwrap();
        assert_eq!(moved.moved_to.as_deref(), Some(SERVER));
        assert!(moved.read_only());
        let listed = serde_json::to_value(moved.listed()).unwrap();
        assert_eq!(listed["movedTo"], SERVER);
        // Every other field as it was.
        assert_eq!(
            Entry {
                moved_to: None,
                outdated_said: None,
                ..moved.clone()
            },
            local
        );
        // Finishing again, or for a server nothing was moved to, does nothing.
        r.finish_move(SERVER).unwrap();
        r.finish_move("https://evil.example").unwrap();
        assert_eq!(
            registry(&d).get(&local.id).unwrap().moved_to.as_deref(),
            Some(SERVER)
        );
        // A moved Workspace cannot have a move pending.
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, "x").unwrap();
        assert!(
            r.add_pending_move(&local.id, SERVER, &file, T0, None)
                .is_err()
        );
        // A Team Workspace is not opened read-only, whatever the file says.
        let team = r
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == Kind::Team)
            .unwrap();
        assert!(!team.read_only());
    }

    #[test]
    fn a_failed_handover_keeps_the_move_for_another_try() {
        // `moveDone({ ok: false })` changes nothing: the next page asks again.
        let d = dirs();
        let r = registry(&d);
        let (_, pending) = moving(&r, b"data");
        assert!(r.handover(SERVER, T0).unwrap().is_some());
        assert!(r.handover(SERVER, T0).unwrap().is_some());
        assert!(r.move_file_path(&pending).exists());
    }

    #[test]
    fn a_cancelled_move_is_forgotten_with_its_file_and_the_workspace_stays() {
        // `moveDone({ ok: false, cancel: true })`: the server can never take it (not empty,
        // or the person is not an Admin), so nothing is left waiting.
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        let path = r.move_file_path(&pending);
        // From another server: nothing is touched.
        r.cancel_move("https://evil.example").unwrap();
        assert!(path.exists());
        assert_eq!(waiting(&r, SERVER, T0), Some(pending));
        r.cancel_move(SERVER).unwrap();
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert_eq!(r.handover(SERVER, T0).unwrap(), None);
        assert!(waiting(&registry(&d), SERVER, T0).is_none());
        // The Local Workspace is as it was, and can be moved again.
        let kept = registry(&d).get(&local.id).unwrap();
        assert_eq!(kept, local);
        assert!(!kept.read_only());
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, "again").unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0, None)
            .unwrap();
        assert_eq!(r.handover(SERVER, T0).unwrap().unwrap().size, 5);
        // Cancelling twice, or when nothing is pending, does nothing.
        r.cancel_move(SERVER).unwrap();
        r.cancel_move(SERVER).unwrap();
        assert!(!path.exists());
        assert_eq!(r.get(&local.id).unwrap().moved_to, None);
    }

    #[test]
    fn move_done_finishes_cancels_or_keeps_the_move() {
        // Not ok, no cancel: kept for another try.
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        let path = r.move_file_path(&pending);
        assert_eq!(r.move_done(SERVER, false, false, T0), Ok(true));
        assert!(path.exists());
        assert!(waiting(&r, SERVER, T0).is_some());
        // Cancel from another server is refused, and touches nothing.
        assert_eq!(
            r.move_done("https://evil.example", false, true, T0),
            Ok(false)
        );
        assert_eq!(
            r.move_done("https://evil.example", true, false, T0),
            Ok(false)
        );
        assert!(path.exists());
        assert!(waiting(&r, SERVER, T0).is_some());
        // Cancel: the move and its file go, the Workspace is not moved.
        assert_eq!(r.move_done(SERVER, false, true, T0), Ok(true));
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert_eq!(r.get(&local.id).unwrap().moved_to, None);
        // Nothing pending any more: refused.
        assert_eq!(r.move_done(SERVER, false, true, T0), Ok(false));
        assert_eq!(r.move_done(SERVER, true, false, T0), Ok(false));
        assert_eq!(r.get(&local.id).unwrap().moved_to, None);

        // ok with cancel: still marked moved.
        let d = dirs();
        let r = registry(&d);
        let (local, pending) = moving(&r, b"data");
        let path = r.move_file_path(&pending);
        assert_eq!(r.move_done(SERVER, true, true, T0), Ok(true));
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert_eq!(
            registry(&d).get(&local.id).unwrap().moved_to.as_deref(),
            Some(SERVER)
        );
    }

    #[test]
    fn a_pending_move_is_dropped_with_its_file_after_a_week() {
        let d = dirs();
        let r = registry(&d);
        let (_, pending) = moving(&r, b"data");
        let path = r.move_file_path(&pending);
        r.prune_moves(T0 + MOVE_KEEPS_MS - 1);
        assert!(path.exists());
        assert!(waiting(&r, SERVER, T0 + MOVE_KEEPS_MS - 1).is_some());
        // A clock set back keeps it.
        assert!(waiting(&r, SERVER, T0 - 5 * MOVE_KEEPS_MS).is_some());
        assert_eq!(r.handover(SERVER, T0 + MOVE_KEEPS_MS).unwrap(), None);
        assert!(!path.exists());
        assert!(waiting(&registry(&d), SERVER, T0).is_none());
    }

    #[test]
    fn a_pending_move_goes_when_either_workspace_is_removed() {
        let d = dirs();
        let r = registry(&d);
        // Forgetting the Team Workspace.
        let (local, pending) = moving(&r, b"data");
        let team = r
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == Kind::Team)
            .unwrap();
        r.remove(&team.id).unwrap();
        assert!(!r.move_file_path(&pending).exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert!(r.get(&local.id).is_ok());
        // Removing the Local Workspace.
        r.remember_team(SERVER).unwrap();
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, "x").unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0, None)
            .unwrap();
        r.remove(&local.id).unwrap();
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
    }

    #[test]
    fn a_new_move_replaces_the_one_before() {
        let d = dirs();
        let r = registry(&d);
        let (local, first) = moving(&r, b"one");
        // The same Workspace again: one file, the new one.
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, "two").unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0 + 5, None)
            .unwrap();
        assert!(!r.move_file_path(&first).exists());
        assert_eq!(waiting(&r, SERVER, T0).unwrap().file, file);
        assert_eq!(r.handover(SERVER, T0).unwrap().unwrap().size, 3);
        // The same Workspace to another server: the move there replaces this one, and its
        // file goes.
        const OTHER: &str = "https://other.example.org";
        r.remember_team(OTHER).unwrap();
        let (moved_file, moved_path) = r.new_move_file().unwrap();
        fs::write(&moved_path, "elsewhere").unwrap();
        r.add_pending_move(&local.id, OTHER, &moved_file, T0 + 6, None)
            .unwrap();
        assert!(!path.exists());
        assert!(waiting(&r, SERVER, T0).is_none());
        assert_eq!(r.handover(SERVER, T0).unwrap(), None);
        assert_eq!(waiting(&r, OTHER, T0).unwrap().file, moved_file);
        assert_eq!(r.handover(OTHER, T0).unwrap().unwrap().size, 9);
        assert_eq!(registry(&d).load().unwrap().pending_moves.len(), 1);
        // And back again.
        let (file, path) = r.new_move_file().unwrap();
        fs::write(&path, "two").unwrap();
        r.add_pending_move(&local.id, SERVER, &file, T0 + 7, None)
            .unwrap();
        assert!(!moved_path.exists());
        assert!(waiting(&r, OTHER, T0).is_none());
        assert_eq!(registry(&d).load().unwrap().pending_moves.len(), 1);
        // Another Workspace to the same server takes its place.
        let other = r.create_local("blank", Some("Other")).unwrap();
        let (file2, path2) = r.new_move_file().unwrap();
        fs::write(&path2, "three").unwrap();
        r.add_pending_move(&other.id, SERVER, &file2, T0, None)
            .unwrap();
        assert!(!path.exists());
        assert_eq!(r.handover(SERVER, T0).unwrap().unwrap().name, "Other");
        // Not to a server that is not remembered, not of a Team Workspace, not a path.
        let (file3, path3) = r.new_move_file().unwrap();
        fs::write(&path3, "x").unwrap();
        assert!(
            r.add_pending_move(&other.id, "https://unknown.example", &file3, T0, None)
                .is_err()
        );
        let team = r.remember_team(SERVER).unwrap();
        assert!(
            r.add_pending_move(&team.id, SERVER, &file3, T0, None)
                .is_err()
        );
        assert!(
            r.add_pending_move("missing", SERVER, &file3, T0, None)
                .is_err()
        );
        for bad in [
            "../workspaces.json",
            "/etc/passwd",
            "x.infall",
            "",
            "a/b.infall",
        ] {
            assert!(
                r.add_pending_move(&other.id, SERVER, bad, T0, None)
                    .is_err(),
                "{bad}"
            );
        }
        // The move that was there is still there.
        assert_eq!(waiting(&r, SERVER, T0).unwrap().file, file2);
    }

    #[test]
    fn a_file_left_by_a_move_cut_short_is_swept_at_the_start() {
        let d = dirs();
        let r = registry(&d);
        let (_, pending) = moving(&r, b"data");
        let kept = r.move_file_path(&pending);
        let left = r.moves_dir().join(".abc.infall.0123.partial");
        fs::write(&left, "half").unwrap();
        let (_, orphan) = r.new_move_file().unwrap();
        fs::write(&orphan, "orphan").unwrap();
        r.sweep_moves();
        assert!(kept.exists());
        assert!(!left.exists());
        assert!(!orphan.exists());
        // No directory yet: nothing to do.
        let e = dirs();
        registry(&e).sweep_moves();
    }

    #[test]
    fn a_hand_written_move_cannot_point_anywhere_else() {
        let d = dirs();
        fs::create_dir_all(&d.config).unwrap();
        let file = "0123456789abcdef0123456789abcdef.infall";
        let text = format!(
            r#"{{"workspaces":[
                {{"id":"l","kind":"local","name":"L","preset":"blank","address":null,"lastOpened":null}},
                {{"id":"m","kind":"local","name":"M","preset":"blank","address":null,"lastOpened":null,"movedTo":"HTTPS://Team.example.org/"}},
                {{"id":"t","kind":"team","name":"T","preset":null,"address":"https://team.example.org","lastOpened":null,"movedTo":"https://x.example"}}
            ],
            "pendingMoves":[
                {{"id":"l","origin":"https://team.example.org/","file":"../../secret.infall","at":1}},
                {{"id":"l","origin":"https://team.example.org","file":"/etc/passwd","at":1}},
                {{"id":"l","origin":"http://evil.example","file":"{file}","at":1}},
                {{"id":"t","origin":"https://team.example.org","file":"{file}","at":1}},
                {{"id":"l","origin":"https://team.example.org","file":"{file}","at":-1}},
                {{"id":"l","origin":"https://team.example.org","file":"{file}","at":5}},
                {{"id":"l","origin":"https://team.example.org","file":"fedcba9876543210fedcba9876543210.infall","at":5}},
                42
            ]}}"#
        );
        fs::write(d.config.join("workspaces.json"), text).unwrap();
        let r = registry(&d);
        let pending = waiting(&r, SERVER, 6).unwrap();
        assert_eq!(pending.file, file);
        assert_eq!(pending.at, 5);
        assert_eq!(r.move_file_path(&pending), r.moves_dir().join(file));
        // Kept moved, written the usual way; a Team Workspace is never moved.
        assert_eq!(r.get("m").unwrap().moved_to.as_deref(), Some(SERVER));
        assert!(r.get("m").unwrap().read_only());
        assert_eq!(r.get("t").unwrap().moved_to, None);
        assert!(!r.get("l").unwrap().read_only());
    }

    #[test]
    fn the_member_is_named_after_the_user() {
        assert_eq!(member_name_from(Some("egor")), "egor");
        assert_eq!(member_name_from(Some("  Ada Lovelace ")), "Ada Lovelace");
        assert_eq!(member_name_from(Some("")), "Me");
        assert_eq!(member_name_from(Some("a\nb")), "Me");
        assert_eq!(member_name_from(Some(&"x".repeat(101))), "Me");
        assert_eq!(member_name_from(None), "Me");
        assert!(!member_name().is_empty());
    }
}
