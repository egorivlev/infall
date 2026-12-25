//! The updater (docs/specs/release.md, section 11): asks the feed, downloads, offers and
//! installs, through Tauri's updater plugin. What it decides by is in `update`, which has no
//! Tauri types and is tested in every build; this is compiled only into a build with an
//! updater.

use super::*;
use crate::update::{DOWNLOAD_LIMIT, FEED_LIMIT, Progress, unless_stalled};
use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder};
use tauri_plugin_updater::{Update, UpdaterExt};

/// The update downloaded and checked, with its bytes.
pub type Package = (Update, Vec<u8>);

/// What `updates.json` keeps, and the menu's "Get beta builds".
struct Settings {
    kept: update::Kept,
    beta_item: Mutex<Option<CheckMenuItem<Wry>>>,
}

/// One check at a time. A second one waits for the first (which may be downloading a
/// new version) and then asks the feed itself: so "Check for updates…", chosen while the
/// app is already checking, answers what was found and not that the check failed.
static CHECKING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// How often the app looks whether a check is due, while it runs (it reads one small
/// file; the feed is asked only when a check is due).
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// The key and the feeds this build was given, into the plugin's configuration.
pub fn configure(context: &mut tauri::Context<Wry>) {
    let plugins = &mut context.config_mut().plugins.0;
    let base = plugins.get("updater").cloned();
    let config = update::plugin_config(
        base.as_ref(),
        update::PUBKEY.unwrap_or_default().trim(),
        update::URL.unwrap_or_default().trim(),
        beta_url(),
    );
    plugins.insert("updater".to_owned(), config);
}

/// The feed of beta builds, if this build was given one.
fn beta_url() -> Option<&'static str> {
    update::BETA_URL.map(str::trim).filter(|u| !u.is_empty())
}

/// The menu's items: "Check for updates…", and "Get beta builds" (ticked when on) in a
/// build that was given a feed of them.
pub fn menu_items<'m>(
    app: &'m AppHandle,
    menu: SubmenuBuilder<'m, Wry, AppHandle>,
) -> tauri::Result<SubmenuBuilder<'m, Wry, AppHandle>> {
    let menu =
        menu.item(&MenuItemBuilder::with_id(CHECK_UPDATES, "Check for updates…").build(app)?);
    if beta_url().is_none() {
        return Ok(menu);
    }
    let settings = app.state::<Settings>();
    let item = CheckMenuItemBuilder::with_id(BETA_UPDATES, "Get beta builds")
        .checked(settings.kept.beta())
        .build(app)?;
    let menu = menu.item(&item);
    *settings.beta_item.lock().unwrap() = Some(item);
    Ok(menu)
}

/// Whether the feed of beta builds is the one to ask: they are wanted, and this build was
/// given one.
fn asks_beta(app: &AppHandle) -> bool {
    beta_url().is_some() && app.state::<Settings>().kept.beta()
}

/// "Get beta builds" was chosen: the menu has ticked or unticked it; that is kept, a beta
/// that is no longer wanted is withdrawn at once, and the feed now wanted is asked.
pub fn beta_toggled(app: &AppHandle) {
    let settings = app.state::<Settings>();
    let item = settings.beta_item.lock().unwrap().clone();
    let Some(on) = item.and_then(|item| item.is_checked().ok()) else {
        return;
    };
    settings.kept.set_beta(on);
    let state = app.state::<AppState>();
    if state.update.lock().unwrap().withdraw_unwanted(on) {
        tell_start_screen(app);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move { automatic(&app).await });
}

/// When the app starts, and then for as long as it runs: a check in the background
/// whenever the last one is a day old (five minutes, with beta builds). Nothing is said unless
/// it finds a new version.
pub fn at_start(app: &AppHandle, config: PathBuf) {
    app.manage(Settings {
        kept: update::Kept::load(config),
        beta_item: Mutex::new(None),
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let due = app.state::<Settings>().kept.check_due(now_ms() as i64);
            if due {
                automatic(&app).await;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    });
}

/// A check nobody asked for. A failed one (no network) is not noted, so it is tried
/// again soon. A version that was not ready before is offered in the open Workspace; the
/// start screen shows its own line.
async fn automatic(app: &AppHandle) {
    let before = ready_version(app);
    let (beta, checked) = check_wanted(app).await;
    if checked != update::Checked::Failed {
        let settings = app.state::<Settings>();
        settings.kept.record_check(now_ms() as i64, beta);
    }
    if let update::Checked::Ready(version) = checked
        && before.as_deref() != Some(version.as_str())
        && app.get_webview_window(MAIN_WINDOW).is_some()
    {
        offer(app, &version);
    }
}

/// The version that is ready to install, if any.
fn ready_version(app: &AppHandle) -> Option<String> {
    let state = app.state::<AppState>();
    let ready = state.update.lock().unwrap();
    ready.version().map(str::to_owned)
}

/// The start screen, if it shows, looks again at once (it also does by itself, now and
/// then): what is ready has changed.
fn tell_start_screen(app: &AppHandle) {
    if let Some(setup) = app.get_webview_window(SETUP_WINDOW) {
        let _ = setup.eval("window.dispatchEvent(new Event('infall-update'))");
    }
}

/// Asks the feed; a newer version is downloaded and its signature checked, then the start
/// screen offers it.
async fn check(app: &AppHandle) -> update::Checked {
    check_wanted(app).await.1
}

/// As [`check`], and whether beta builds were wanted. Asked again when "Get beta builds" was
/// ticked or unticked meanwhile: the answer is always about the feed that is wanted now.
async fn check_wanted(app: &AppHandle) -> (bool, update::Checked) {
    let _one_at_a_time = CHECKING.lock().await;
    let settings = app.state::<Settings>();
    loop {
        let wanted = settings.kept.beta();
        let checked = ask_feed(app, wanted && beta_url().is_some()).await;
        if settings.kept.beta() == wanted {
            tell_start_screen(app);
            return (wanted, checked);
        }
    }
}

/// Asks one feed (`beta`: the one of beta builds), and downloads what it offers.
async fn ask_feed(app: &AppHandle, beta: bool) -> update::Checked {
    use update::Checked;
    let state = app.state::<AppState>();
    let still_ready = || match ready_version(app) {
        Some(version) => Checked::Ready(version),
        None => Checked::UpToDate,
    };
    let feed = update::feed(beta, update::URL.unwrap_or_default(), beta_url());
    let build = update::build_number(update::BUILD);
    let updater = Url::parse(feed).ok().and_then(|feed| {
        app.updater_builder()
            .version_comparator(move |current, remote| {
                update::offers(&current, build, &remote.version)
            })
            .endpoints(vec![feed])
            .and_then(|builder| builder.build())
            .ok()
    });
    let Some(updater) = updater else {
        return Checked::Failed;
    };
    let nothing_yet = Progress::default();
    let found = match unless_stalled(FEED_LIMIT, &nothing_yet, updater.check()).await {
        Some(Ok(Some(found))) => found,
        Some(Ok(None)) => {
            state.update.lock().unwrap().nothing_newer(beta);
            return still_ready();
        }
        Some(Err(error)) => {
            eprintln!("Infall: the update check failed: {error}");
            return Checked::Failed;
        }
        None => {
            eprintln!("Infall: the update check failed: the feed did not answer in time");
            return Checked::Failed;
        }
    };
    let Some(version) = update::shown_version(&found.version) else {
        return Checked::Failed;
    };
    if !state.update.lock().unwrap().wants(&version, beta) {
        return still_ready();
    }
    // `download` checks the signature against the key built into the app.
    let progress = Progress::default();
    let download = found.download(|_, _| progress.made(), || {});
    match unless_stalled(DOWNLOAD_LIMIT, &progress, download).await {
        Some(Ok(bytes)) => {
            eprintln!("Infall: version {version} is downloaded, checked and ready to install");
            // Looked at with the lock held: unticking withdraws what is ready before or after.
            let mut ready = state.update.lock().unwrap();
            ready.keep(version, beta, (found, bytes), asks_beta(app));
            drop(ready);
            still_ready()
        }
        Some(Err(error)) => {
            eprintln!("Infall: the update was not downloaded: {error}");
            Checked::Failed
        }
        None => {
            eprintln!("Infall: the update was not downloaded: the server stopped sending it");
            Checked::Failed
        }
    }
}

/// "Check for updates…": checks now, whenever the last check was, and says what it found
/// in a message of the system's (the Member asked). A version that is ready is offered.
pub fn check_from_menu(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let checked = check(&app).await;
        if let update::Checked::Ready(version) = &checked {
            return offer(&app, version);
        }
        let current = app.package_info().version.to_string();
        let (title, text) = checked.message(&current);
        say(&app, title, text, rfd::MessageButtons::Ok, |_| {});
    });
}

/// Asks, in a message of the system's over the window in front: "Restart to update", or
/// later. Restarting leaves the open Workspace first.
fn offer(app: &AppHandle, version: &str) {
    // One question at a time: a newer build found while it is showing is on the start
    // screen's line, and is what "Restart to update" installs.
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let (title, text, restart, later) = update::ready_question(version);
    let buttons = rfd::MessageButtons::OkCancelCustom(restart.to_owned(), later.to_owned());
    let asked = app.clone();
    say(app, title, text, buttons, move |answer| {
        ASKING.store(false, Ordering::Release);
        if question::goes(restart, &answer) {
            tauri::async_runtime::spawn(restart_to_update(asked));
        }
    });
}

/// "Restart to update" from the message: the open Workspace is left as "Switch Workspace…"
/// leaves it, unless the person stays, then the update is installed as from the start screen.
/// If it cannot be, the start screen says why and keeps its own line and button.
async fn restart_to_update(app: AppHandle) {
    // Withdrawn while the question was showing: the open Workspace is not left for nothing.
    if ready_version(&app).is_none() {
        let (title, text) = update::no_longer_offered();
        return say(&app, title, text, rfd::MessageButtons::Ok, |_| {});
    }
    if app.get_webview_window(MAIN_WINDOW).is_some() {
        let leaving = app.clone();
        let left = tauri::async_runtime::spawn_blocking(move || {
            may_leave(&leaving, Way::Update).map(|attempt| switch(&leaving, attempt))
        });
        // Stayed: the update waits, as after "Later".
        let Ok(Some(())) = left.await else {
            return;
        };
        for _ in 0..100 {
            if app.get_webview_window(MAIN_WINDOW).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let state = app.state::<AppState>();
    if let Err(message) = install(&app, &state).await {
        eprintln!("Infall: the update was not installed: {message}");
        let _ = open_setup(&app, Some(message));
    }
}

/// Backs every Local Workspace up, then installs the update and starts again. Until the
/// backups are made the update can still be withdrawn (`beta_toggled`), and then nothing is
/// installed; once the installer has begun it is not stopped.
pub async fn install(app: &AppHandle, state: &AppState) -> Result<(), String> {
    if app.get_webview_window(MAIN_WINDOW).is_some() {
        return Err("Close the open workspace first.".to_owned());
    }
    let _opening = state
        .opening
        .try_lock()
        .map_err(|_| "A workspace is being opened; try again in a moment.".to_owned())?;
    if ready_version(app).is_none() {
        return Err(update::no_longer_offered().1);
    }
    state.stopped().await;
    back_up_every_workspace(app).await?;
    let taken = state.update.lock().unwrap().take();
    let Some((found, bytes)) = taken else {
        return Err(update::no_longer_offered().1);
    };
    let installed = tauri::async_runtime::spawn_blocking(move || found.install(&bytes)).await;
    match installed {
        // On Windows the installer has taken over and the app has ended before this.
        Ok(Ok(())) => app.restart(),
        Ok(Err(error)) => {
            eprintln!("Infall: the update was not installed: {error}");
            Err(
                "The update could not be installed. Infall is unchanged; download the new \
                 version from the download page instead."
                    .to_owned(),
            )
        }
        Err(_) => Err("The update could not be installed. Try again.".to_owned()),
    }
}
