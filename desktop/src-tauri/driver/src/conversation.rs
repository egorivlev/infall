//! Files and a folder the Member gives the sidebar's Claude Code for one Conversation
//! (docs/specs/desktop.md, M21). No Tauri types.
//!
//! Each Conversation that has a file has its own owner-only folder
//! `<work_root>/conversations/<id>/`, which becomes the run's working directory; a folder the
//! Member opened is only remembered (canonicalised) and passed with `--add-dir`. The page
//! never learns a path: it gets ids, names and sizes.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use infall_proc::make_private_dir;

use crate::Access;

/// At most this many files in one Conversation.
pub const MAX_FILES: usize = 20;
/// Each file at most this large.
pub const MAX_FILE_BYTES: u64 = 30 * 1024 * 1024;
/// All of a Conversation's files together at most this large.
pub const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
/// A file's name is cut to this many characters.
const MAX_NAME_CHARS: usize = 120;

const NOT_ADDED: &str = "The file could not be added. Try again.";
/// A run of a Conversation with files whose folder cannot be made ready.
pub const NOT_READY: &str =
    "Infall could not prepare the folder for your files. Start a new conversation.";

/// A file added to a Conversation, as the page is told of it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AddedFile {
    pub id: String,
    pub name: String,
    pub size: u64,
}

#[derive(Default)]
struct Conversation {
    files: Vec<AddedFile>,
    /// Canonical; never told to the page.
    folder: Option<PathBuf>,
    /// It has had a file or a folder at some moment: until it is forgotten it counts as one
    /// with files, since the Claude session it resumes still holds what it read ("Once
    /// given, always held", desktop.md M21). Only `forget` clears it.
    given: bool,
    /// Files being written now: (ticket, name, size). See [`Conversations::reserve`].
    pending: Vec<(u64, String, u64)>,
}

/// A name taken in a Conversation's folder for a file that is being written outside the
/// lock; [`Conversations::commit`] or [`Conversations::cancel`] ends it.
#[derive(Debug)]
pub struct Reservation {
    conversation: String,
    ticket: u64,
    page: u64,
    /// Where to write the bytes (a new file: nothing is there yet).
    pub path: PathBuf,
}

/// Every Conversation's files and folder, under `root` (`<work_root>/conversations`).
pub struct Conversations {
    root: PathBuf,
    open: HashMap<String, Conversation>,
    next_id: u64,
    /// Which page the Conversations belong to: grows with every `forget_all` (a page load,
    /// the window closing). A dialog or an upload begun for an earlier page cannot add to
    /// the next one's.
    page: u64,
}

/// A Conversation id the page chose: 1–64 characters of `[A-Za-z0-9_-]`.
pub fn is_conversation_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Windows' device names: a file named so (with any extension, in any case) is the device.
const DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A file name made safe, also for Windows: no path separators or other characters Windows
/// refuses (`< > : " / \ | ? *`), no control characters, no leading dots, at most 120
/// characters, never a device name (`_` goes before one); empty becomes "file".
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    let cut: String = trimmed.chars().take(MAX_NAME_CHARS).collect();
    let cut = cut.trim_end().trim_end_matches('.').to_string();
    if cut.is_empty() {
        return "file".to_string();
    }
    let stem = cut.split('.').next().unwrap_or("").trim_end();
    if DEVICE_NAMES.iter().any(|d| d.eq_ignore_ascii_case(stem)) {
        let prefixed = format!("_{cut}");
        return prefixed.chars().take(MAX_NAME_CHARS).collect();
    }
    cut
}

/// `name`, or `name (2)`, `name (3)`… before the extension, whichever `taken` does not hold.
fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|candidate| !taken(candidate))
        .expect("some number is free")
}

/// Is `folder` (canonical) a filesystem root, or the Member's home folder or the app's work
/// folder, or one that holds either, or one inside the work folder (other Conversations'
/// files are there)?
fn is_too_wide(folder: &Path, home: Option<&Path>, work_root: Option<&Path>) -> bool {
    let canonical = |p: Option<&Path>| p.and_then(|p| p.canonicalize().ok());
    let work = canonical(work_root);
    folder.parent().is_none()
        || canonical(home).is_some_and(|h| h.starts_with(folder))
        || work
            .as_ref()
            .is_some_and(|w| w.starts_with(folder) || folder.starts_with(w))
}

/// What a folder that would expose the app is refused with.
pub const TOO_WIDE: &str = "Choose a folder inside your home folder, not one that holds it.";

impl Conversations {
    /// Conversations kept under `root`. Whatever an earlier run of the app left there is
    /// deleted (desktop.md: "deleted … when the app starts").
    pub fn new(root: PathBuf) -> Self {
        let conversations = Self {
            root,
            open: HashMap::new(),
            next_id: 0,
            page: 0,
        };
        conversations.remove_checked(&conversations.root);
        conversations
    }

    /// The page the Conversations now belong to; see [`reserve_for`](Self::reserve_for) and
    /// [`open_folder_for`](Self::open_folder_for).
    pub fn page(&self) -> u64 {
        self.page
    }

    /// Deletes `path` (inside `root`) only when the work folder passes its check: nothing is
    /// deleted through a work folder that is a link or someone else's.
    fn remove_checked(&self, path: &Path) {
        if self.check_work_root().is_ok() {
            let _ = remove_tree(path);
        }
    }

    /// Where the Conversation's files are kept.
    fn dir(&self, conversation: &str) -> PathBuf {
        self.root.join(conversation)
    }

    /// The app's work folder (where the MCP config lies), which holds `root`.
    fn work_root(&self) -> Option<&Path> {
        self.root.parent()
    }

    /// The work folder, checked as before a run: a real directory, this user's, owner-only.
    fn check_work_root(&self) -> io::Result<()> {
        match self.work_root() {
            Some(work) => crate::prepare_root(work),
            None => Err(io::Error::other("no work folder")),
        }
    }

    /// Checks that one more file of `size` bytes fits; the sentence says which limit it passes.
    pub fn check_room(&self, conversation: &str, size: u64) -> Result<(), String> {
        if !is_conversation_id(conversation) {
            return Err(NOT_ADDED.into());
        }
        let (count, total) = self.open.get(conversation).map_or((0, 0), |c| {
            (
                c.files.len() + c.pending.len(),
                c.files.iter().map(|f| f.size).sum::<u64>()
                    + c.pending.iter().map(|p| p.2).sum::<u64>(),
            )
        });
        if count >= MAX_FILES {
            return Err(format!(
                "A Conversation can have at most {MAX_FILES} files. Take one away first."
            ));
        }
        if size > MAX_FILE_BYTES {
            return Err(format!(
                "The file is too large to add (at most {} MB).",
                MAX_FILE_BYTES / (1024 * 1024)
            ));
        }
        if total + size > MAX_TOTAL_BYTES {
            return Err(format!(
                "The files of a Conversation can be at most {} MB in all.",
                MAX_TOTAL_BYTES / (1024 * 1024)
            ));
        }
        Ok(())
    }

    /// Takes a safe, unused form of `name` for a file of `size` bytes, so that its bytes can
    /// be written without holding whatever guards `self`.
    pub fn reserve(
        &mut self,
        conversation: &str,
        name: &str,
        size: u64,
    ) -> Result<Reservation, String> {
        self.reserve_for(self.page, conversation, name, size)
    }

    /// [`reserve`](Self::reserve) for a call that began on `page`: refused if the page has
    /// gone since.
    pub fn reserve_for(
        &mut self,
        page: u64,
        conversation: &str,
        name: &str,
        size: u64,
    ) -> Result<Reservation, String> {
        if page != self.page {
            return Err(NOT_ADDED.into());
        }
        self.check_room(conversation, size)?;
        let dir = self.dir(conversation);
        self.check_work_root()
            .and_then(|()| prepare(&self.root))
            .and_then(|()| prepare(&dir))
            .map_err(|_| NOT_ADDED.to_owned())?;
        let wanted = safe_name(name);
        self.next_id += 1;
        let ticket = self.next_id;
        let entry = self.open.entry(conversation.to_owned()).or_default();
        let name = unique_name(&wanted, |candidate| {
            entry
                .files
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(candidate))
                || entry
                    .pending
                    .iter()
                    .any(|p| p.1.eq_ignore_ascii_case(candidate))
                || dir.join(candidate).exists()
        });
        entry.pending.push((ticket, name.clone(), size));
        Ok(Reservation {
            conversation: conversation.to_owned(),
            ticket,
            page,
            path: dir.join(name),
        })
    }

    /// The reserved file has been written: it is the Conversation's now. If the Conversation
    /// was forgotten meanwhile, what was written is deleted and the file is not added.
    pub fn commit(&mut self, reservation: Reservation) -> Result<AddedFile, String> {
        let same_page = reservation.page == self.page;
        let taken = self
            .open
            .get_mut(&reservation.conversation)
            .filter(|_| same_page)
            .and_then(|c| {
                let at = c.pending.iter().position(|p| p.0 == reservation.ticket)?;
                let (ticket, name, size) = c.pending.remove(at);
                let added = AddedFile {
                    id: format!("f{ticket}"),
                    name,
                    size,
                };
                c.files.push(added.clone());
                c.given = true;
                Some(added)
            });
        taken.ok_or_else(|| {
            let _ = fs::remove_file(&reservation.path);
            NOT_ADDED.to_owned()
        })
    }

    /// The reserved file was not written: the name is free again, and anything half
    /// written is deleted.
    pub fn cancel(&mut self, reservation: Reservation) {
        if let Some(c) = self.open.get_mut(&reservation.conversation) {
            c.pending.retain(|p| p.0 != reservation.ticket);
        }
        let _ = fs::remove_file(&reservation.path);
    }

    /// Writes `bytes` into the Conversation's folder under a safe, unused form of `name`
    /// ([`reserve`](Self::reserve), write, [`commit`](Self::commit) in one).
    pub fn add_file(
        &mut self,
        conversation: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<AddedFile, String> {
        let reservation = self.reserve(conversation, name, bytes.len() as u64)?;
        match write_new(&reservation.path, bytes) {
            Ok(()) => self.commit(reservation),
            Err(_) => {
                self.cancel(reservation);
                Err(NOT_ADDED.to_owned())
            }
        }
    }

    /// Takes a file away (deleting it). Nothing happens for an unknown one.
    pub fn remove_file(&mut self, conversation: &str, id: &str) {
        let dir = self.dir(conversation);
        if let Some(c) = self.open.get_mut(conversation)
            && let Some(at) = c.files.iter().position(|f| f.id == id)
        {
            let file = c.files.remove(at);
            let _ = fs::remove_file(dir.join(&file.name));
        }
    }

    /// Opens `chosen` (what the system's dialog gave) as the Conversation's folder, replacing
    /// an earlier one; its display name. A root, and a folder that is or holds the home folder
    /// or the app's work folder, are refused.
    pub fn open_folder(
        &mut self,
        conversation: &str,
        chosen: &Path,
        home: Option<&Path>,
    ) -> Result<String, String> {
        self.open_folder_for(self.page, conversation, chosen, home)
    }

    /// [`open_folder`](Self::open_folder) for a dialog that was opened on `page`: refused if
    /// the page has gone since.
    pub fn open_folder_for(
        &mut self,
        page: u64,
        conversation: &str,
        chosen: &Path,
        home: Option<&Path>,
    ) -> Result<String, String> {
        if page != self.page || !is_conversation_id(conversation) {
            return Err("The folder could not be opened.".into());
        }
        self.check_work_root()
            .map_err(|_| "The folder could not be opened.".to_owned())?;
        let folder = chosen
            .canonicalize()
            .ok()
            .filter(|f| f.is_dir())
            .ok_or("The folder could not be opened.")?;
        if is_too_wide(&folder, home, self.work_root()) {
            return Err(TOO_WIDE.into());
        }
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "folder".to_owned());
        let entry = self.open.entry(conversation.to_owned()).or_default();
        entry.folder = Some(folder);
        entry.given = true;
        Ok(name)
    }

    pub fn close_folder(&mut self, conversation: &str) {
        if let Some(c) = self.open.get_mut(conversation) {
            c.folder = None;
        }
    }

    /// Deletes the Conversation's files and forgets its folder.
    pub fn forget(&mut self, conversation: &str) {
        if is_conversation_id(conversation) {
            self.open.remove(conversation);
            self.remove_checked(&self.dir(conversation));
        }
    }

    /// Every Conversation, as when the window closes.
    pub fn forget_all(&mut self) {
        self.open.clear();
        self.page += 1;
        self.remove_checked(&self.root);
    }

    /// What a run of this Conversation may read: `None` when it never had a file or a
    /// folder, and the run is as before M21. One that had them keeps its folder as working
    /// directory, `--restricted` and the hold header even when none is left; if its folder
    /// cannot be made ready the run is refused (`Err`), never run as a plain one.
    pub fn access(&self, conversation: &str) -> Result<Option<Access>, String> {
        let Some(c) = self.open.get(conversation).filter(|c| c.given) else {
            return Ok(None);
        };
        let cwd = self.dir(conversation);
        self.check_work_root()
            .and_then(|()| prepare(&self.root))
            .and_then(|()| prepare(&cwd))
            .map_err(|_| NOT_READY.to_owned())?;
        Ok(Some(Access {
            cwd,
            folder: c.folder.clone(),
            files: c.files.iter().map(|f| f.name.clone()).collect(),
        }))
    }
}

/// An owner-only folder that is a real directory (not a link).
fn prepare(dir: &Path) -> io::Result<()> {
    make_private_dir(dir)?;
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::Error::other("not a directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a new owner-only file; never through something already there.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_short_plain_words() {
        for good in ["a", "conv-1_A", &"x".repeat(64)] {
            assert!(is_conversation_id(good), "{good}");
        }
        for bad in ["", "../x", "a b", "a/b", "é", &"x".repeat(65), "a.b"] {
            assert!(!is_conversation_id(bad), "{bad}");
        }
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("paper.pdf"), "paper.pdf");
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name("a\\b:c"), "a_b_c");
        assert_eq!(safe_name("..hidden"), "hidden");
        assert_eq!(safe_name(".env"), "env");
        assert_eq!(safe_name("tab\there\n"), "tab_here_");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name(" ... "), "file");
        assert_eq!(safe_name("trailing."), "trailing");
        // Windows: its reserved characters, and its device names in any case and with any
        // extension.
        assert_eq!(safe_name("a<b>c:d\"e|f?g*h.txt"), "a_b_c_d_e_f_g_h.txt");
        for device in [
            "CON",
            "con.txt",
            "Nul",
            "aux.tar.gz",
            "COM1",
            "lpt9.log",
            "PRN ",
        ] {
            let safe = safe_name(device);
            assert!(safe.starts_with('_'), "{device} -> {safe}");
        }
        for fine in ["CONSOLE.txt", "COM10", "nullable", "LPT", "my con.txt"] {
            assert!(!safe_name(fine).starts_with('_'), "{fine}");
        }
        assert_eq!(safe_name("con.txt"), "_con.txt");
        let long = safe_name(&"é".repeat(200));
        assert_eq!(long.chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn a_clash_gets_a_number_before_the_extension() {
        let taken = ["notes.txt", "notes (2).txt", "README"];
        let t = |c: &str| taken.contains(&c);
        assert_eq!(unique_name("notes.txt", t), "notes (3).txt");
        assert_eq!(unique_name("README", t), "README (2)");
        assert_eq!(unique_name("new.md", t), "new.md");
    }

    #[test]
    fn files_are_kept_owner_only_within_the_limits_and_forgotten() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("conversations");
        fs::create_dir_all(root.join("left-over")).unwrap();
        let mut c = Conversations::new(root.clone());
        assert!(!root.exists(), "an earlier run's folders are gone");
        assert_eq!(c.access("c1").unwrap(), None);

        let a = c.add_file("c1", "notes.txt", b"hello").unwrap();
        let b = c.add_file("c1", "notes.txt", b"again").unwrap();
        assert_eq!((a.name.as_str(), a.size), ("notes.txt", 5));
        assert_eq!(b.name, "notes (2).txt");
        assert_ne!(a.id, b.id);
        let dir = root.join("c1");
        assert_eq!(fs::read(dir.join("notes (2).txt")).unwrap(), b"again");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&root), 0o700);
            assert_eq!(mode(&dir), 0o700);
            assert_eq!(mode(&dir.join("notes.txt")), 0o600);
        }
        let access = c.access("c1").unwrap().unwrap();
        assert_eq!(access.cwd, dir);
        assert_eq!(access.files, ["notes.txt", "notes (2).txt"]);
        assert_eq!(access.folder, None);

        c.remove_file("c1", &a.id);
        assert!(!dir.join("notes.txt").exists());
        c.remove_file("c1", "nope");
        c.remove_file("c1", &b.id);
        // Once given, always held: with nothing left it is still a Conversation with files.
        let after = c.access("c1").unwrap().expect("still marked");
        assert_eq!(after.cwd, dir);
        assert!(after.files.is_empty() && after.folder.is_none());
        c.close_folder("c1");
        assert!(c.access("c1").unwrap().is_some());
        // Only `forget` clears the mark.
        c.forget("c1");
        assert_eq!(c.access("c1").unwrap(), None);

        // Limits.
        assert!(c.check_room("c2", MAX_FILE_BYTES).is_ok());
        assert!(
            c.check_room("c2", MAX_FILE_BYTES + 1)
                .unwrap_err()
                .contains("at most 30 MB")
        );
        assert!(c.check_room("../x", 1).is_err());
        for i in 0..MAX_FILES {
            c.add_file("c2", &format!("f{i}"), b"x").unwrap();
        }
        assert!(
            c.add_file("c2", "one more", b"x")
                .unwrap_err()
                .contains("at most 20 files")
        );
        let mut big = Conversations::new(tmp.path().join("big"));
        big.open.entry("c".into()).or_default().files = (0..6)
            .map(|i| AddedFile {
                id: format!("x{i}"),
                name: format!("n{i}"),
                size: MAX_FILE_BYTES,
            })
            .collect();
        assert!(
            big.check_room("c", MAX_FILE_BYTES)
                .unwrap_err()
                .contains("200 MB in all")
        );

        c.forget("c2");
        assert!(!root.join("c2").exists());
        assert_eq!(c.access("c2").unwrap(), None);
        c.add_file("c3", "a", b"a").unwrap();
        c.forget_all();
        assert!(!root.exists());
        assert_eq!(c.access("c3").unwrap(), None);
    }

    #[test]
    fn a_folder_is_canonical_and_never_one_that_holds_home_the_work_folder_or_a_root() {
        let tmp = tempfile::tempdir().unwrap();
        // The work folder is `tmp/work`; the home folder `tmp/people/m`.
        let work = tmp.path().join("work");
        let home = tmp.path().join("people/m");
        let notes = home.join("Notes");
        fs::create_dir_all(&notes).unwrap();
        fs::create_dir_all(&work).unwrap();
        let mut c = Conversations::new(work.join("conversations"));
        let via = home.join("Notes/../Notes");
        assert_eq!(c.open_folder("c", &via, Some(&home)).unwrap(), "Notes");
        let access = c.access("c").unwrap().unwrap();
        assert_eq!(access.folder, Some(notes.canonicalize().unwrap()));
        assert!(access.files.is_empty());
        for wide in [
            home.clone(),
            tmp.path().join("people"),
            tmp.path().to_path_buf(),
            work.clone(),
            // Inside the work folder: other Conversations' files are there.
            work.join("conversations"),
            PathBuf::from("/"),
        ] {
            fs::create_dir_all(&wide).unwrap();
            assert_eq!(
                c.open_folder("c", &wide, Some(&home)),
                Err(TOO_WIDE.to_owned()),
                "{}",
                wide.display()
            );
        }
        assert!(
            c.open_folder("c", &tmp.path().join("missing"), Some(&home))
                .is_err()
        );
        // Refused ones leave the earlier folder.
        assert_eq!(
            c.access("c").unwrap().unwrap().folder,
            Some(notes.canonicalize().unwrap())
        );
        c.close_folder("c");
        let after = c.access("c").unwrap().expect("once given, always held");
        assert_eq!(after.folder, None);
        // A refused folder marks nothing.
        assert!(c.open_folder("d", &home, Some(&home)).is_err());
        assert_eq!(c.access("d").unwrap(), None);
        c.forget("c");
        assert_eq!(c.access("c").unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_work_folder_that_others_could_enter_or_a_link_is_put_right_or_refused() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        fs::create_dir_all(&work).unwrap();
        fs::set_permissions(&work, fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = Conversations::new(work.join("conversations"));
        c.add_file("c", "a", b"a").unwrap();
        assert_eq!(
            fs::metadata(&work).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // A work folder that is a link: neither a file nor a folder is taken.
        let real = tmp.path().join("elsewhere");
        fs::create_dir_all(&real).unwrap();
        let linked = tmp.path().join("linked");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let mut c = Conversations::new(linked.join("conversations"));
        assert!(c.add_file("c", "a", b"a").is_err());
        let notes = tmp.path().join("notes");
        fs::create_dir_all(&notes).unwrap();
        assert!(c.open_folder("c", &notes, None).is_err());
        assert_eq!(c.access("c").unwrap(), None);
    }

    #[test]
    fn a_file_written_while_its_conversation_is_forgotten_is_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = Conversations::new(tmp.path().join("work/conversations"));
        let first = c.reserve("c", "a.txt", 3).unwrap();
        let second = c.reserve("c", "a.txt", 3).unwrap();
        assert_ne!(first.path, second.path, "a reserved name is taken");
        // Pending files count toward the limits.
        let big = c.reserve("c", "big", MAX_FILE_BYTES).unwrap();
        c.cancel(big);
        write_new(&first.path, b"one").unwrap();
        let added = c.commit(first).unwrap();
        assert_eq!((added.name.as_str(), added.size), ("a.txt", 3));
        // Forgotten while the second was being written: not added, and nothing is left.
        c.forget("c");
        fs::create_dir_all(second.path.parent().unwrap()).unwrap();
        write_new(&second.path, b"two").unwrap();
        let path = second.path.clone();
        assert!(c.commit(second).is_err());
        assert!(!path.exists());
        assert_eq!(c.access("c").unwrap(), None);
    }

    #[test]
    fn a_dialog_or_an_upload_that_outlives_its_page_adds_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let notes = tmp.path().join("notes");
        fs::create_dir_all(&notes).unwrap();
        let mut c = Conversations::new(tmp.path().join("work/conversations"));
        let page = c.page();
        // A folder dialog open while the page reloads.
        c.forget_all();
        assert_ne!(c.page(), page);
        assert!(c.open_folder_for(page, "c", &notes, None).is_err());
        assert_eq!(c.access("c").unwrap(), None, "not marked");
        // An upload begun on the old page.
        assert!(c.reserve_for(page, "c", "a.txt", 1).is_err());
        // One reserved, then the page goes, then it is written: deleted, not added.
        let page = c.page();
        let reservation = c.reserve_for(page, "c", "a.txt", 3).unwrap();
        let path = reservation.path.clone();
        c.forget_all();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_new(&path, b"abc").unwrap();
        assert!(c.commit(reservation).is_err());
        assert!(!path.exists());
        assert_eq!(c.access("c").unwrap(), None);
        // The current page still works.
        let page = c.page();
        assert!(c.open_folder_for(page, "c", &notes, None).is_ok());
        assert!(c.access("c").unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_deleted_through_a_work_folder_that_fails_its_check() {
        let tmp = tempfile::tempdir().unwrap();
        // The work folder is a link to somewhere else, which holds a `conversations` folder.
        let real = tmp.path().join("elsewhere");
        let kept = real.join("conversations/c/keep.txt");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&kept, b"keep").unwrap();
        let linked = tmp.path().join("work");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        let mut c = Conversations::new(linked.join("conversations"));
        assert!(kept.exists(), "not deleted at the start");
        c.forget("c");
        assert!(kept.exists(), "not deleted by forget");
        c.forget_all();
        assert!(kept.exists(), "not deleted by forget_all");
    }

    #[cfg(unix)]
    #[test]
    fn a_marked_conversation_whose_folder_cannot_be_made_ready_is_refused_not_run_plain() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        let mut c = Conversations::new(work.join("conversations"));
        c.add_file("c", "a.txt", b"a").unwrap();
        assert!(c.access("c").unwrap().is_some());
        // The Conversation's folder is replaced by a file.
        fs::remove_dir_all(work.join("conversations/c")).unwrap();
        fs::write(work.join("conversations/c"), b"not a folder").unwrap();
        assert_eq!(c.access("c"), Err(NOT_READY.to_owned()));
        // A Conversation never given files is still a plain run.
        assert_eq!(c.access("other").unwrap(), None);
    }
}
