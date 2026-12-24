//! Updates (docs/specs/release.md, section 11; the plan's M20): what the app knows about them
//! without Tauri types. The check itself is Tauri's updater plugin, in `shell/updating.rs`,
//! compiled only into a build made with the `updater` feature **and** both `INFALL_UPDATE_PUBKEY` and
//! `INFALL_UPDATE_URL` set (build.rs then sets `cfg(infall_updater)`). Any other build has no
//! updater at all and says nothing about updates.
// In a build without the updater most of this is unused, on purpose: it is still compiled and
// tested everywhere.
#![cfg_attr(not(infall_updater), allow(dead_code, unused_imports))]

use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

#[path = "update_endpoint.rs"]
mod endpoint;
#[cfg(test)]
use endpoint::endpoint_allowed;
pub use endpoint::is_loopback_http;

/// Whether this build checks for updates.
#[cfg(test)]
pub const ENABLED: bool = cfg!(infall_updater);
/// The feed's public key and address, as they were when the app was built.
pub const PUBKEY: Option<&str> = option_env!("INFALL_UPDATE_PUBKEY");
pub const URL: Option<&str> = option_env!("INFALL_UPDATE_URL");
/// The feed of beta builds (one for every change to the code), if the build was given one:
/// only then does the menu offer "Get beta builds".
pub const BETA_URL: Option<&str> = option_env!("INFALL_UPDATE_BETA_URL");
/// Which build of its version this is: a number that grows with every change to the code
/// (the commit's time, `YYYYMMDDHHMM` in UTC). Not given: 0, older than any build of a feed.
pub const BUILD: Option<&str> = option_env!("INFALL_BUILD");

/// The automatic check runs at most this often (ms): once a day.
pub const CHECK_EVERY_MS: i64 = 24 * 60 * 60 * 1000;
/// With beta builds: every five minutes.
pub const BETA_CHECK_EVERY_MS: i64 = 5 * 60 * 1000;
/// In the app's config folder: when the last automatic check was made, and whether beta
/// builds are wanted.
const FILE: &str = "updates.json";

/// How often the automatic check runs (ms).
pub fn check_every(beta: bool) -> i64 {
    if beta {
        BETA_CHECK_EVERY_MS
    } else {
        CHECK_EVERY_MS
    }
}

/// What [`FILE`] keeps, read once when the app starts (only one copy runs, `folder_lock`).
/// From then on what is in memory counts: a tick that cannot be written still holds for this
/// run, and is written with the next thing that can be. Changing and writing are one step, so
/// a check that is noted and a tick that changes at that moment cannot undo each other.
pub struct Kept {
    config: PathBuf,
    now: Mutex<KeptNow>,
}

#[derive(Clone, Copy)]
struct KeptNow {
    /// When the last automatic check that worked was made (unix ms).
    last_check: Option<i64>,
    beta: bool,
}

impl Kept {
    pub fn load(config: PathBuf) -> Kept {
        let stored = stored(&config).unwrap_or_default();
        let last_check = stored.get("lastCheck").and_then(Value::as_i64);
        let now = KeptNow {
            last_check: last_check.filter(|t| *t >= 0),
            beta: stored.get("beta").and_then(Value::as_bool) == Some(true),
        };
        Kept {
            config,
            now: Mutex::new(now),
        }
    }

    /// Whether beta builds are wanted ("Get beta builds" in the menu). Off unless switched on.
    pub fn beta(&self) -> bool {
        self.now.lock().unwrap().beta
    }

    /// Switches beta builds on or off. The last check is forgotten: the other feed has not
    /// been asked yet.
    pub fn set_beta(&self, on: bool) {
        self.change(|now| {
            *now = KeptNow {
                last_check: None,
                beta: on,
            }
        });
    }

    /// Notes that an automatic check was made at `now`, when beta builds were wanted or not
    /// (`beta`). Not when that has changed since: the feed wanted now was not the one asked.
    pub fn record_check(&self, now: i64, beta: bool) {
        self.change(|kept| {
            if kept.beta == beta {
                kept.last_check = Some(now);
            }
        });
    }

    /// Whether the automatic check is due at `now` (unix ms; see [`check_every`]): never made,
    /// made that long ago or more, or made "later" than that from now (a clock that was wrong
    /// then).
    pub fn check_due(&self, now: i64) -> bool {
        let kept = *self.now.lock().unwrap();
        let every = check_every(kept.beta);
        match kept.last_check {
            None => true,
            Some(last) => now.saturating_sub(last) >= every || last > now + every,
        }
    }

    fn change(&self, change: impl FnOnce(&mut KeptNow)) {
        let mut now = self.now.lock().unwrap();
        change(&mut now);
        let mut value = json!({ "beta": now.beta });
        if let Some(last) = now.last_check {
            value["lastCheck"] = json!(last);
        }
        // Written with the lock held, so what is written last is what counts.
        if let Err(error) = store(&self.config, &value) {
            eprintln!("Infall: {FILE} could not be written: {error}");
        }
    }
}

fn stored(config: &Path) -> Option<serde_json::Map<String, Value>> {
    let text = fs::read_to_string(config.join(FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The address of the feed to ask: the beta one when beta builds are wanted and this build
/// was given one, otherwise the versions' own.
pub fn feed<'a>(wants_beta: bool, url: &'a str, beta_url: Option<&'a str>) -> &'a str {
    let beta_url = beta_url.map(str::trim).filter(|u| !u.is_empty());
    match beta_url {
        Some(beta_url) if wants_beta => beta_url,
        _ => url.trim(),
    }
}

fn store(config: &Path, value: &Value) -> io::Result<()> {
    fs::create_dir_all(config)?;
    let tmp = config.join(format!("{FILE}.tmp"));
    let written =
        fs::write(&tmp, value.to_string()).and_then(|()| fs::rename(&tmp, config.join(FILE)));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// The number in `INFALL_BUILD`; 0 when it was not given or is not a number.
pub fn build_number(text: Option<&str>) -> u64 {
    text.and_then(|t| t.trim().parse().ok()).unwrap_or(0)
}

/// Whether the feed's `remote` is newer than this app (`current`, build `build`): a higher
/// version; or the same version with a build number higher than this app's. The versions'
/// feed names no build, so it only ever offers a higher version; the beta feed names the
/// build of every change.
pub fn offers(current: &semver::Version, build: u64, remote: &semver::Version) -> bool {
    use std::cmp::Ordering;
    match remote.cmp_precedence(current) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => remote
            .build
            .as_str()
            .parse::<u64>()
            .is_ok_and(|theirs| theirs > build),
    }
}

/// A version that was downloaded and checked, waiting to be installed.
#[derive(Debug)]
struct Waiting<P> {
    version: String,
    /// It came from the feed of beta builds.
    beta: bool,
    package: P,
}

/// What "Restart to update" installs, if anything: at most one version, with the `package`
/// that installing it takes.
#[derive(Debug)]
pub struct Ready<P>(Option<Waiting<P>>);

impl<P> Default for Ready<P> {
    fn default() -> Self {
        Self(None)
    }
}

impl<P> Ready<P> {
    /// The version that is ready.
    pub fn version(&self) -> Option<&str> {
        self.0.as_ref().map(|w| w.version.as_str())
    }

    /// Whether `version`, offered by a feed (`beta`: the one of beta builds), is worth
    /// downloading: not when it is ready already, nor when what is ready came from the other
    /// feed and is as new or newer. Within one feed the last word counts, also an older one.
    pub fn wants(&self, version: &str, beta: bool) -> bool {
        let Some(ready) = &self.0 else {
            return true;
        };
        if ready.version == version {
            return false;
        }
        let parse = |v: &str| semver::Version::parse(v).ok();
        match (parse(&ready.version), parse(version)) {
            (Some(mine), Some(theirs)) if ready.beta != beta => {
                offers(&mine, build_number(Some(mine.build.as_str())), &theirs)
            }
            _ => true,
        }
    }

    /// `version` was downloaded and checked: it is what is ready now, unless it is a beta and
    /// they are not wanted any more (`wants_beta`, as it is now, after the download).
    pub fn keep(&mut self, version: String, beta: bool, package: P, wants_beta: bool) {
        if beta && !wants_beta {
            return;
        }
        self.0 = Some(Waiting {
            version,
            beta,
            package,
        });
    }

    /// "Get beta builds" is on or off (`wants_beta`): a beta that is ready is withdrawn when
    /// it is off. A published version stays, whatever the tick. Whether one was withdrawn.
    pub fn withdraw_unwanted(&mut self, wants_beta: bool) -> bool {
        self.0.take_if(|w| w.beta && !wants_beta).is_some()
    }

    /// A feed (`beta`: the one of beta builds) answered that it has nothing newer than this
    /// app: what it offered before is withdrawn. What came from the other feed stays.
    pub fn nothing_newer(&mut self, beta: bool) {
        self.0.take_if(|w| w.beta == beta);
    }

    /// Takes the package, to install it.
    pub fn take(&mut self) -> Option<P> {
        self.0.take().map(|w| w.package)
    }
}

/// How long the feed has to answer.
pub const FEED_LIMIT: Duration = Duration::from_secs(30);
/// How long a download may go on without a byte arriving. (There is no limit on the whole of
/// it: a slow network is not a stalled one.)
pub const DOWNLOAD_LIMIT: Duration = Duration::from_secs(60);

/// Counts what a piece of work has got done, for [`unless_stalled`].
#[derive(Default)]
pub struct Progress(AtomicU64);

impl Progress {
    pub fn made(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn so_far(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Runs `work` to its end, or gives up on it (`None`) once `limit`, or at most twice that, has
/// passed without `progress`. Work given up on is dropped; for a request, that ends it.
pub async fn unless_stalled<T>(
    limit: Duration,
    progress: &Progress,
    work: impl Future<Output = T>,
) -> Option<T> {
    let mut work = std::pin::pin!(work);
    loop {
        let before = progress.so_far();
        match tokio::time::timeout(limit, work.as_mut()).await {
            Ok(done) => return Some(done),
            Err(_) if progress.so_far() == before => return None,
            Err(_) => {}
        }
    }
}

/// A version as a sentence names it: `0.9.1`, and a beta build `0.9.1 (build 202611281846)`.
pub fn spoken_version(version: &str) -> String {
    match version.split_once('+') {
        Some((core, build)) if !build.is_empty() => format!("{core} (build {build})"),
        _ => version.to_owned(),
    }
}

/// The start screen's line once a new version has been downloaded and checked.
pub fn ready_notice(version: &str) -> String {
    format!(
        "Infall {} is ready — Restart to update",
        spoken_version(version)
    )
}

/// The question asked when a new version is ready: its title, its text, and its two buttons
/// (install now, or not now).
pub fn ready_question(version: &str) -> (&'static str, String, &'static str, &'static str) {
    (
        "A new version of Infall is ready",
        format!(
            "Infall {} has been downloaded. Restart to update: your workspaces are backed up \
             first, and Infall opens again as the new version.",
            spoken_version(version)
        ),
        RESTART,
        "Later",
    )
}

/// The answer to "Restart to update" when the version was withdrawn meanwhile: a title and a
/// text.
pub fn no_longer_offered() -> (&'static str, String) {
    (
        "Nothing was installed",
        "That update is no longer offered. Infall is unchanged.".to_owned(),
    )
}

/// The button that installs the update.
pub const RESTART: &str = "Restart to update";

/// A version as the feed may write it, made safe to show: digits, letters, `.`, `-`, `+`,
/// at most 32 characters. `None` if nothing plausible is left.
pub fn shown_version(version: &str) -> Option<String> {
    let v = version.trim().trim_start_matches('v');
    let ok = !v.is_empty()
        && v.len() <= 32
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
    ok.then(|| v.to_owned())
}

/// The updater plugin's configuration (`plugins.updater` in tauri.conf.json, whose `pubkey`
/// and `endpoints` are left empty there), filled in from what the build was given. Plain
/// `http://` is allowed only to this computer, for trying an update against a local feed.
/// `endpoints` is the versions' feed; the check itself names the feed it asks (`feed`).
pub fn plugin_config(
    base: Option<&Value>,
    pubkey: &str,
    url: &str,
    beta_url: Option<&str>,
) -> Value {
    let mut config = base.cloned().filter(Value::is_object).unwrap_or(json!({}));
    let object = config.as_object_mut().expect("an object");
    object.insert("pubkey".into(), json!(pubkey));
    object.insert("endpoints".into(), json!([url]));
    object.insert(
        "dangerousInsecureTransportProtocol".into(),
        json!(is_loopback_http(url) || beta_url.is_some_and(is_loopback_http)),
    );
    config
}

/// What the menu's "Check for updates…" says when it is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// A newer version was downloaded and checked.
    Ready(String),
    /// This is the newest.
    UpToDate,
    /// The feed did not answer, or answered something unusable.
    Failed,
}

impl Checked {
    pub fn message(&self, current: &str) -> (&'static str, String) {
        match self {
            Checked::Ready(version) => {
                let (title, text, ..) = ready_question(version);
                (title, text)
            }
            Checked::UpToDate => (
                "Infall is up to date",
                format!("Infall {current} is the newest version."),
            ),
            Checked::Failed => (
                "No update could be checked",
                "Infall could not reach its update server. Check the network and try again later."
                    .to_owned(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    #[test]
    fn the_check_is_made_at_most_once_a_day() {
        let tmp = tempfile::tempdir().unwrap();
        // The folder need not be there yet.
        let config = tmp.path().join("config");
        let kept = Kept::load(config.clone());
        assert_eq!(check_every(false), CHECK_EVERY_MS);
        assert!(kept.check_due(NOW));
        kept.record_check(NOW, false);
        // Now, and in the next run of the app.
        for kept in [kept, Kept::load(config.clone())] {
            assert!(!kept.check_due(NOW + 1));
            assert!(!kept.check_due(NOW + CHECK_EVERY_MS - 1));
            assert!(kept.check_due(NOW + CHECK_EVERY_MS));
            // A clock set back an hour does not check again; one set back by days does.
            assert!(!kept.check_due(NOW - 3_600_000));
            assert!(kept.check_due(NOW - 2 * CHECK_EVERY_MS));
        }
        // A damaged file: checked again.
        for damaged in ["not json", r#"{"lastCheck":-5}"#] {
            fs::write(config.join(FILE), damaged).unwrap();
            assert!(Kept::load(config.clone()).check_due(NOW), "{damaged}");
        }
        assert!(!config.join(format!("{FILE}.tmp")).exists());
    }

    #[test]
    fn beta_builds_are_off_until_switched_on_and_checked_every_five_minutes() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let kept = Kept::load(config.clone());
        assert!(!kept.beta());
        kept.record_check(NOW, false);
        assert!(!kept.beta());
        // Switching forgets the last check: the other feed is asked at once.
        kept.set_beta(true);
        assert!(kept.beta() && Kept::load(config.clone()).beta());
        assert!(kept.check_due(NOW + 1));
        // A check does not switch it off again.
        kept.record_check(NOW, true);
        for kept in [&kept, &Kept::load(config.clone())] {
            assert!(kept.beta());
            assert!(!kept.check_due(NOW + BETA_CHECK_EVERY_MS - 1));
            assert!(kept.check_due(NOW + BETA_CHECK_EVERY_MS));
        }
        kept.set_beta(false);
        assert!(!kept.beta() && !Kept::load(config.clone()).beta());
        for damaged in ["not json", "[]", r#"{"beta":"yes"}"#] {
            fs::write(config.join(FILE), damaged).unwrap();
            assert!(!Kept::load(config.clone()).beta(), "{damaged}");
        }
    }

    #[test]
    fn a_choice_that_cannot_be_written_holds_for_this_run() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let kept = Kept::load(config.clone());
        kept.set_beta(true);
        // Nothing can be written there any more.
        fs::remove_file(config.join(FILE)).unwrap();
        fs::create_dir(config.join(FILE)).unwrap();
        fs::write(config.join(FILE).join("in the way"), "").unwrap();
        assert!(kept.beta());
        kept.set_beta(false);
        assert!(!kept.beta(), "unticked stays unticked");
        kept.set_beta(true);
        assert!(kept.beta());
        // Nor is the feed asked every minute because a check could not be noted.
        kept.record_check(NOW, true);
        assert!(!kept.check_due(NOW + 1));
        // Once it can be written again, all of it is.
        fs::remove_dir_all(config.join(FILE)).unwrap();
        kept.record_check(NOW + 5, true);
        let next_run = Kept::load(config);
        assert!(next_run.beta() && !next_run.check_due(NOW + 6));
    }

    #[test]
    fn a_check_that_ends_as_the_tick_changes_does_not_undo_it() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let kept = Kept::load(config.clone());
        kept.set_beta(true);
        kept.set_beta(false);
        // The beta feed's answer, noted late: the versions' feed has still not been asked.
        kept.record_check(NOW, true);
        assert!(!kept.beta() && kept.check_due(NOW + 1));
        // The two at the same moment, many times.
        for _ in 0..200 {
            kept.set_beta(true);
            std::thread::scope(|s| {
                s.spawn(|| kept.record_check(NOW, true));
                s.spawn(|| kept.set_beta(false));
            });
            assert!(!kept.beta());
            assert!(!Kept::load(config.clone()).beta());
        }
    }

    const BETA: &str = "0.9.1+202612010000";

    /// `version` ready, from the feed of betas or of versions; the package is its name.
    fn ready(version: &str, beta: bool) -> Ready<String> {
        let mut ready = Ready::default();
        ready.keep(version.to_owned(), beta, version.to_owned(), beta);
        ready
    }

    #[test]
    fn what_is_downloaded_is_ready_until_it_is_taken_to_be_installed() {
        let mut r = Ready::default();
        assert_eq!(r.version(), None);
        assert!(r.take().is_none());
        r.keep("0.9.4".to_owned(), false, "bytes", false);
        assert_eq!(r.version(), Some("0.9.4"));
        assert!(!r.wants("0.9.4", false), "never downloaded twice");
        assert_eq!(r.take(), Some("bytes"));
        // Taken once: an install under way is not started again, nor offered.
        assert_eq!(r.version(), None);
        assert!(r.take().is_none());
    }

    #[test]
    fn unticking_beta_builds_withdraws_a_beta_that_is_ready() {
        let mut r = ready(BETA, true);
        assert!(!r.withdraw_unwanted(true), "still wanted");
        assert_eq!(r.version(), Some(BETA));
        assert!(r.withdraw_unwanted(false));
        assert_eq!(r.version(), None);
        assert!(r.take().is_none(), "“Restart to update” finds nothing");
        assert!(!r.withdraw_unwanted(false), "nothing left to withdraw");
        // Ticked again: the beta feed's build is downloaded again.
        assert!(!r.withdraw_unwanted(true));
        assert!(r.wants(BETA, true));
        r.keep(BETA.to_owned(), true, BETA.to_owned(), true);
        assert_eq!(r.version(), Some(BETA));
    }

    #[test]
    fn a_published_version_stays_ready_whatever_the_tick() {
        let mut r = ready("0.9.4", false);
        assert!(!r.withdraw_unwanted(false));
        assert!(!r.withdraw_unwanted(true));
        assert_eq!(r.version(), Some("0.9.4"));
        // The beta feed, asked now, has nothing newer than this app: that says nothing about
        // the published version.
        r.nothing_newer(true);
        assert_eq!(r.version(), Some("0.9.4"));
        // Nor does an older beta take its place; a later build of it, or a higher version, does.
        assert!(!r.wants("0.9.3+202612010000", true));
        assert!(!r.wants("0.9.4-rc.1", true));
        assert!(r.wants("0.9.4+202612010000", true));
        assert!(r.wants("0.9.5+202612010000", true));
    }

    #[test]
    fn a_beta_whose_tick_goes_while_it_downloads_is_not_kept() {
        let mut r = Ready::default();
        r.keep(BETA.to_owned(), true, (), false);
        assert_eq!(r.version(), None);
        // A published version is, whichever way the tick went meanwhile.
        r.keep("0.9.4".to_owned(), false, (), true);
        assert_eq!(r.version(), Some("0.9.4"));
        // And the beta that is not kept takes nothing away.
        r.keep(BETA.to_owned(), true, (), false);
        assert_eq!(r.version(), Some("0.9.4"));
    }

    #[test]
    fn a_feed_can_take_back_what_it_offered() {
        for beta in [false, true] {
            let mut r = ready("0.9.4", beta);
            r.nothing_newer(beta);
            assert_eq!(r.version(), None);
            // Another one of the same feed is downloaded even when it is older.
            assert!(ready("0.9.5", beta).wants("0.9.4", beta));
        }
    }

    const LIMIT: Duration = Duration::from_millis(400);

    fn run<T>(work: impl Future<Output = T>) -> T {
        tauri::async_runtime::block_on(work)
    }

    #[test]
    fn work_that_stalls_is_given_up() {
        let began = std::time::Instant::now();
        let long = Duration::from_secs(10);
        let slept = run(unless_stalled(LIMIT, &Progress::default(), async move {
            tokio::time::sleep(long).await
        }));
        assert_eq!(slept, None);
        assert!(began.elapsed() < long / 2);
    }

    #[test]
    fn work_that_goes_on_may_take_longer_than_the_limit() {
        let progress = Progress::default();
        let done = run(unless_stalled(LIMIT, &progress, async {
            for _ in 0..12 {
                tokio::time::sleep(LIMIT / 4).await;
                progress.made();
            }
            "all of it"
        }));
        assert_eq!(done, Some("all of it"));
    }

    #[test]
    fn a_download_that_stops_half_way_is_given_up() {
        let progress = Progress::default();
        let done = run(unless_stalled(LIMIT, &progress, async {
            for _ in 0..4 {
                tokio::time::sleep(LIMIT / 4).await;
                progress.made();
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }));
        assert_eq!(done, None);
    }

    #[test]
    fn the_beta_feed_is_asked_only_when_wanted_and_given() {
        let (versions, betas) = ("https://example.org/v.json", "https://example.org/b.json");
        assert_eq!(feed(false, versions, Some(betas)), versions);
        assert_eq!(feed(true, versions, Some(betas)), betas);
        assert_eq!(feed(true, versions, None), versions);
        assert_eq!(feed(true, versions, Some("  ")), versions);
    }

    #[test]
    fn a_higher_version_or_a_later_build_of_the_same_is_newer() {
        let v = |text: &str| semver::Version::parse(text).unwrap();
        let mine = v("0.9.0");
        let build = 202611281846;
        // The versions' feed: a higher version only.
        assert!(offers(&mine, build, &v("0.9.1")));
        assert!(offers(&mine, build, &v("1.0.0-rc.1")));
        assert!(!offers(&mine, build, &v("0.9.0")));
        assert!(!offers(&mine, build, &v("0.8.9")));
        assert!(!offers(&v("1.0.0"), build, &v("1.0.0-rc.1")));
        // The beta feed: also a later build of the same version, never an earlier one.
        assert!(offers(&mine, build, &v("0.9.0+202611281847")));
        assert!(!offers(&mine, build, &v("0.9.0+202611281846")));
        assert!(!offers(&mine, build, &v("0.9.0+202611270000")));
        assert!(offers(&mine, build, &v("0.9.1+202611010000")));
        assert!(!offers(&mine, build, &v("0.8.0+202612010000")));
        assert!(!offers(&mine, build, &v("0.9.0+abc")));
        // A build that was given no number is older than any build of the feed.
        assert_eq!(build_number(None), 0);
        assert_eq!(build_number(Some("x")), 0);
        assert_eq!(build_number(Some(" 202611281846 ")), build);
        assert!(offers(&mine, 0, &v("0.9.0+1")));
    }

    #[test]
    fn the_notice_names_the_version() {
        assert_eq!(
            ready_notice("0.9.1"),
            "Infall 0.9.1 is ready — Restart to update"
        );
        assert_eq!(
            ready_notice("0.9.1+202611281846"),
            "Infall 0.9.1 (build 202611281846) is ready — Restart to update"
        );
        assert_eq!(spoken_version("0.9.1+"), "0.9.1+");
        assert_eq!(shown_version("v0.9.1").as_deref(), Some("0.9.1"));
        assert_eq!(
            shown_version(" 1.0.0-rc.1+b7 ").as_deref(),
            Some("1.0.0-rc.1+b7")
        );
        for bad in ["", "v", "1.0 <script>", "1.0\n2", &"9".repeat(33)] {
            assert_eq!(shown_version(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_https_or_this_computer_is_a_feed() {
        for good in [
            "https://downloads.example.org/infall/latest.json",
            "https://example.org/{{target}}/{{arch}}/{{current_version}}",
            "http://127.0.0.1:8765/latest.json",
            "http://localhost/latest.json",
            "http://[::1]:9000/latest.json",
        ] {
            assert!(endpoint_allowed(good), "{good}");
        }
        for bad in [
            "http://downloads.example.org/latest.json",
            "http://127.0.0.1.evil.example/latest.json",
            "http://localhost.evil.example/",
            "http://127.0.0.1:x/",
            "https://",
            "https://user@example.org/",
            "ftp://example.org/",
            "https://example.org/a b",
            "",
        ] {
            assert!(!endpoint_allowed(bad), "{bad}");
        }
        assert!(is_loopback_http("http://127.0.0.1:8765/latest.json"));
        assert!(!is_loopback_http("https://127.0.0.1/"));
    }

    #[test]
    fn the_plugin_is_configured_from_what_the_build_was_given() {
        let base =
            json!({ "pubkey": "", "endpoints": [], "windows": { "installMode": "passive" } });
        let config = plugin_config(
            Some(&base),
            "KEY",
            "https://example.org/latest.json",
            Some("https://example.org/beta.json"),
        );
        assert_eq!(
            config,
            json!({
                "pubkey": "KEY",
                "endpoints": ["https://example.org/latest.json"],
                "dangerousInsecureTransportProtocol": false,
                "windows": { "installMode": "passive" }
            })
        );
        let local = plugin_config(None, "KEY", "http://127.0.0.1:8765/latest.json", None);
        assert_eq!(local["dangerousInsecureTransportProtocol"], json!(true));
        let local_beta = plugin_config(
            None,
            "KEY",
            "https://example.org/latest.json",
            Some("http://127.0.0.1:8765/beta.json"),
        );
        assert_eq!(
            local_beta["dangerousInsecureTransportProtocol"],
            json!(true)
        );
        assert_eq!(
            local["endpoints"],
            json!(["http://127.0.0.1:8765/latest.json"])
        );
    }

    #[test]
    fn todays_builds_have_no_updater() {
        // The updater is there only with the feature and both values; a plain `cargo build`
        // (today's builds) has neither, and the app then says nothing about updates.
        let given = |v: Option<&str>| v.is_some_and(|v| !v.trim().is_empty());
        assert_eq!(
            ENABLED,
            cfg!(feature = "updater") && given(PUBKEY) && given(URL)
        );
        if ENABLED {
            assert!(URL.is_some_and(endpoint_allowed));
            assert!(BETA_URL.is_none_or(|u| u.trim().is_empty() || endpoint_allowed(u.trim())));
        }
    }

    #[test]
    fn the_menu_says_what_the_check_found() {
        let (title, text) = Checked::Ready("0.9.1".into()).message("0.9.0");
        assert_eq!(title, "A new version of Infall is ready");
        assert!(text.starts_with("Infall 0.9.1 has been downloaded. Restart to update:"));
        let (_, text) = Checked::UpToDate.message("0.9.0");
        assert_eq!(text, "Infall 0.9.0 is the newest version.");
        assert!(
            Checked::Failed
                .message("0.9.0")
                .1
                .contains("could not reach")
        );
    }
}
