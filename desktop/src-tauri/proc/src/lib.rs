//! What the Claude Code driver and the Runner share: a child process that leads its own
//! process group and is killed together with everything it started, and directories only
//! the owner can enter.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

/// Puts the child in a process group of its own, so that it and everything it starts can be
/// signalled together.
pub fn own_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    job::no_console_window(command);
    #[cfg(not(any(unix, windows)))]
    let _ = command;
}

/// Puts the child in a session of its own: a process group of its own, and no controlling
/// terminal either. For an interactive shell, which would otherwise try to take the
/// terminal the app was started from.
pub fn own_session(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setsid` is async-signal-safe and touches no memory of the parent. It
        // cannot fail here (the new child is never a group leader); an error would only
        // leave the child in the parent's session.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    job::no_console_window(command);
    #[cfg(not(any(unix, windows)))]
    let _ = command;
}

/// A child that leads its own process group. Dropping it kills the whole group.
///
/// Windows has no process groups: there the child is put into a job object right after it
/// was started, and killing the job kills it and everything it started from then on. There
/// is no polite request on Windows; stopping is always a kill.
pub struct Group {
    pub child: Child,
    reaped: bool,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Group {
    /// `child` must have been started with [`own_process_group`] or [`own_session`].
    pub fn new(child: Child) -> Self {
        Self {
            #[cfg(windows)]
            job: job::Job::holding(&child),
            child,
            reaped: false,
        }
    }

    /// The id of the process, which is also the id of its group.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Signals the whole group. Only called while the leader has not been reaped, so the
    /// group id cannot have been reused for another process.
    #[cfg(unix)]
    fn signal(&self, signal: libc::c_int) {
        let Ok(pid) = libc::pid_t::try_from(self.child.id()) else {
            return;
        };
        if pid > 1 {
            // SAFETY: `kill` with a negative pid signals a process group; it touches no
            // memory. An error (the group is already gone) is fine to ignore.
            unsafe {
                libc::kill(-pid, signal);
            }
        }
    }

    /// Has the leader exited? Looks without reaping it, so its id stays reserved.
    #[cfg(unix)]
    pub fn exited(&self) -> bool {
        if self.reaped {
            return true;
        }
        let pid = libc::id_t::from(self.child.id());
        // SAFETY: `info` is a valid, zeroed `siginfo_t` that `waitid` only writes to.
        // `WNOWAIT` leaves the child waitable for `Child::wait`.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let result = libc::waitid(
                libc::P_PID,
                pid,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            );
            result != 0 || info.si_pid() != 0
        }
    }

    /// Has the leader exited?
    #[cfg(not(unix))]
    pub fn exited(&mut self) -> bool {
        self.reaped || !matches!(self.child.try_wait(), Ok(None))
    }

    fn wait_exit(&mut self, grace: Duration) {
        let deadline = Instant::now() + grace;
        while !self.exited() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Kills whatever is left of the group and collects the leader's exit status. `None`
    /// when that was already done.
    pub fn kill_and_reap(&mut self) -> Option<ExitStatus> {
        if self.reaped {
            return None;
        }
        #[cfg(unix)]
        self.signal(libc::SIGKILL);
        #[cfg(not(unix))]
        {
            // Windows: everything in the job; then the process itself, in case there is no job.
            #[cfg(windows)]
            if let Some(job) = &self.job {
                job.kill();
            }
            let _ = self.child.kill();
        }
        self.reaped = true;
        self.child.wait().ok()
    }

    /// The work is over: give the process `grace` to exit by itself, then remove whatever is
    /// left of its group. Returns the leader's exit status.
    pub fn finish(&mut self, grace: Duration) -> Option<ExitStatus> {
        if self.reaped {
            return None;
        }
        self.wait_exit(grace);
        self.kill_and_reap()
    }

    /// Stop now: ask politely, wait `grace`, then kill the whole group.
    pub fn terminate(&mut self, grace: Duration) -> Option<ExitStatus> {
        if self.reaped {
            return None;
        }
        #[cfg(unix)]
        {
            self.signal(libc::SIGTERM);
            self.wait_exit(grace);
        }
        // Nothing was asked, so there is nothing to wait for.
        #[cfg(not(unix))]
        let _ = grace;
        self.kill_and_reap()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}

/// Creates `dir` (and its parents) so that only the owner can enter it.
pub fn make_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// How many bytes this user can still write to the disk the folder `dir` is on. `None` when
/// the system does not say.
pub fn free_space(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let dir = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut disk = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `dir` ends in a NUL and outlives the call; `disk` has the size it writes.
        let disk = unsafe {
            if libc::statvfs(dir.as_ptr(), disk.as_mut_ptr()) != 0 {
                return None;
            }
            disk.assume_init()
        };
        // Of different widths on macOS and Linux.
        #[allow(clippy::unnecessary_cast)]
        (disk.f_bavail as u64).checked_mul(disk.f_frsize as u64)
    }
    #[cfg(windows)]
    {
        disk::free_space(dir)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = dir;
        None
    }
}

/// [`free_space`], with what the system would make room for: macOS keeps files it can delete
/// when the room is needed (caches, what is in iCloud too), and Finder counts them as free. More
/// than this cannot be written; that all of it can, at once, is not certain.
pub fn free_space_at_most(dir: &Path) -> Option<u64> {
    let now = free_space(dir)?;
    #[cfg(target_os = "macos")]
    let now = now.max(purgeable::free_space(dir).unwrap_or(0));
    Some(now)
}

/// Is `path` a file this user could execute?
pub fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The prefix the app's own environment variables had before the rename: `QOOP_PYTHON_BIN`
/// for `INFALL_PYTHON_BIN` (docs/specs/desktop.md, "Names before the rename").
pub const OLD_ENV_PREFIX: &str = "QOOP_";

/// The variable `name` (an `INFALL_…` name) from the environment; empty counts as not set.
/// When it is not set and its name before the rename (`QOOP_…`) is, that one is used, and
/// one warning line on standard error names the variable to set instead.
pub fn env_var_os(name: &str) -> Option<std::ffi::OsString> {
    env_var_os_in(
        name,
        |n| std::env::var_os(n),
        |old, new| {
            eprintln!("Infall: {old} is read as {new}, its name since the rename: rename it")
        },
    )
}

/// [`env_var_os`] with the environment and the warning explicit.
pub fn env_var_os_in(
    name: &str,
    get: impl Fn(&str) -> Option<std::ffi::OsString>,
    warn: impl FnOnce(&str, &str),
) -> Option<std::ffi::OsString> {
    let set = |n: &str| get(n).filter(|v| !v.is_empty());
    if let Some(value) = set(name) {
        return Some(value);
    }
    let old = format!("{OLD_ENV_PREFIX}{}", name.strip_prefix("INFALL_")?);
    let value = set(&old)?;
    warn(&old, name);
    Some(value)
}

/// Windows: the job object that stands in for the process group, and starting console
/// programs without a console window. Four calls into kernel32, which every Windows program
/// links anyway; no crate is needed for them.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    /// `CREATE_NO_WINDOW`: the app has no console, and without this flag Windows would open
    /// a console window for every console program it starts (`python.exe`, `claude.exe`).
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn no_console_window(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    // A `HANDLE` is pointer-sized; `isize` here, so that a `Job` can move between threads.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const u8, name: *const u16) -> isize;
        fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
        fn TerminateJobObject(job: isize, exit_code: u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    pub struct Job(isize);

    impl Job {
        /// A new job with `child` in it. Processes `child` starts from now on are in it
        /// too; one it started in the instant before is not. `None` if Windows refuses,
        /// and then only the process itself can be killed.
        pub fn holding(child: &Child) -> Option<Self> {
            // SAFETY: both arguments may be null (default security, no name). The process
            // handle belongs to `child`, which outlives this call.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job == 0 {
                    return None;
                }
                let job = Self(job);
                (AssignProcessToJobObject(job.0, child.as_raw_handle() as isize) != 0)
                    .then_some(job)
            }
        }

        /// Ends every process in the job.
        pub fn kill(&self) {
            // SAFETY: the handle is a job this value owns. An error is fine to ignore.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this value and closed only here.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// macOS: the room on a disk as the system counts it for something the person asked for. Five
/// calls into CoreFoundation, which every Mac program links anyway; no crate is needed.
#[cfg(target_os = "macos")]
mod purgeable {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null;

    type Ref = *const c_void;
    /// `kCFNumberSInt64Type`.
    const SINT64: isize = 4;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        // Since macOS 10.13; the app needs 11.
        static kCFURLVolumeAvailableCapacityForImportantUsageKey: Ref;
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: Ref,
            path: *const u8,
            length: isize,
            is_directory: u8,
        ) -> Ref;
        fn CFURLCopyResourcePropertyForKey(
            url: Ref,
            key: Ref,
            value: *mut Ref,
            error: *mut Ref,
        ) -> u8;
        fn CFNumberGetValue(number: Ref, kind: isize, value: *mut i64) -> u8;
        fn CFRelease(object: Ref);
    }

    /// `None` when it is not known; some disks say 0.
    pub fn free_space(dir: &Path) -> Option<u64> {
        let path = dir.as_os_str().as_bytes();
        let mut bytes = 0i64;
        // SAFETY: `path` is as long as said and outlives the call that copies it. What
        // "Create" and "Copy" return is this function's own, looked at for null, and released
        // once. The property of that key is a CFNumber.
        let known = unsafe {
            let length = isize::try_from(path.len()).ok()?;
            let url = CFURLCreateFromFileSystemRepresentation(null(), path.as_ptr(), length, 1);
            if url.is_null() {
                return None;
            }
            let mut value: Ref = null();
            let key = kCFURLVolumeAvailableCapacityForImportantUsageKey;
            let found =
                CFURLCopyResourcePropertyForKey(url, key, &mut value, std::ptr::null_mut()) != 0;
            CFRelease(url);
            if !found || value.is_null() {
                return None;
            }
            let read = CFNumberGetValue(value, SINT64, &mut bytes) != 0;
            CFRelease(value);
            read
        };
        known.then_some(bytes)?.try_into().ok()
    }
}

/// Windows: the room on a disk. One more call into kernel32, as in `job`.
#[cfg(windows)]
mod disk {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }

    pub fn free_space(dir: &Path) -> Option<u64> {
        let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: `dir` ends in a NUL and outlives the call; the two others may be null.
        let known = unsafe {
            GetDiskFreeSpaceExW(
                dir.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (known != 0).then_some(free)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |n| {
            pairs
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| OsString::from(v))
        }
    }

    fn no_warning(old: &str, new: &str) {
        panic!("no warning expected, got {old} for {new}");
    }

    #[test]
    fn the_room_left_on_a_disk_is_known_and_a_missing_folder_has_none() {
        let here = free_space(&std::env::temp_dir()).unwrap();
        // More than a kilobyte, less than any disk: it is in bytes.
        assert!(here > 1024 && here < 1 << 60, "{here}");
        assert_eq!(free_space(Path::new("no such folder")), None);
    }

    #[test]
    fn what_the_system_would_make_room_for_is_never_less_than_the_room_there_is() {
        let dir = std::env::temp_dir();
        let at_most = free_space_at_most(&dir).unwrap();
        // Other programs write meanwhile.
        let now = free_space(&dir).unwrap().saturating_sub(1 << 30);
        assert!(at_most >= now && at_most < 1 << 60, "{at_most} {now}");
        assert_eq!(free_space_at_most(Path::new("no such folder")), None);
        // It is asked for each time, and gives back what it takes.
        for _ in 0..100 {
            assert!(free_space_at_most(&dir).is_some());
        }
    }

    /// The figure Finder shows, by the system's own tool, for what the two would differ in.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_room_on_a_mac_is_what_the_system_says_for_important_things() {
        let script = "ObjC.import('Foundation'); \
            const url = $.NSURL.fileURLWithPath($.NSTemporaryDirectory()); \
            const key = 'NSURLVolumeAvailableCapacityForImportantUsageKey'; \
            String(url.resourceValuesForKeysError($([key]), null).objectForKey(key).js)";
        let said = Command::new("osascript")
            .args(["-l", "JavaScript", "-e", script])
            .output();
        let said = said.ok().and_then(|o| String::from_utf8(o.stdout).ok());
        let Some(said) = said.and_then(|s| s.trim().parse::<u64>().ok()) else {
            eprintln!("SKIPPED: osascript did not say the room on this disk");
            return;
        };
        let ours = free_space_at_most(&std::env::temp_dir()).unwrap();
        let now = free_space(&std::env::temp_dir()).unwrap();
        // They are asked one after the other, on a disk that is in use.
        assert!(
            ours.abs_diff(said.max(now)) < 1 << 30,
            "{ours} {said} {now}"
        );
    }

    #[test]
    fn a_variable_is_read_under_its_name_before_the_rename_with_one_warning() {
        let both = env(&[("INFALL_PYTHON_BIN", "/new"), ("QOOP_PYTHON_BIN", "/old")]);
        assert_eq!(
            env_var_os_in("INFALL_PYTHON_BIN", both, no_warning),
            Some("/new".into())
        );
        let mut warned = Vec::new();
        let old = env(&[("QOOP_PYTHON_BIN", "/old")]);
        let value = env_var_os_in("INFALL_PYTHON_BIN", old, |o, n| {
            warned.push(format!("{o}>{n}"))
        });
        assert_eq!(value, Some("/old".into()));
        assert_eq!(warned, vec!["QOOP_PYTHON_BIN>INFALL_PYTHON_BIN".to_owned()]);
        let fallback = env(&[("INFALL_CLAUDE_BIN", ""), ("QOOP_CLAUDE_BIN", "/old")]);
        assert_eq!(
            env_var_os_in("INFALL_CLAUDE_BIN", fallback, |_, _| {}),
            Some("/old".into())
        );
        let empty = env(&[("INFALL_CLAUDE_BIN", ""), ("QOOP_CLAUDE_BIN", "")]);
        assert_eq!(env_var_os_in("INFALL_CLAUDE_BIN", empty, no_warning), None);
        assert_eq!(
            env_var_os_in("INFALL_CLAUDE_BIN", env(&[]), no_warning),
            None
        );
        let other = env(&[("QOOP_PATH", "/x")]);
        assert_eq!(env_var_os_in("PATH", other, no_warning), None);
    }
}
