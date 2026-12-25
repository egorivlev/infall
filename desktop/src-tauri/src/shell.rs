//! The Tauri layer: windows, the menu, and the commands. Everything with a rule in it lives
//! in `address`, `bridge`, `portable`, `webui`, `workspaces` and the `infall-claude-driver`,
//! `infall-runner` and `infall-server` crates; this file only connects them to Tauri.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use infall_claude_driver::conversation::{AddedFile, Conversations};
use infall_claude_driver::sessions::HeldSessions;
use infall_claude_driver::{AiEvent, Cancel, Driver, Status};
use infall_runner::{ApprovalView, DecideError, Runner, SettingsView};
use infall_server::local::{
    LocalOptions, LocalServer, PortError, Preset, export_workspace, import_workspace, start_local,
};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::{CapabilityBuilder, Channel};
use tauri::menu::{
    MenuBuilder, MenuItem, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder,
};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{
    AppHandle, Manager, RunEvent, State, Url, Webview, WebviewUrl, WebviewWindowBuilder,
    WindowEvent, Wry,
};

use crate::address::{self, Navigation};
use crate::bridge::{
    self, EditItem, MAIN_WINDOW, SETTINGS_WINDOW, SETUP_WINDOW, SendRequest, Step, UndoSteps,
};
#[cfg(target_os = "macos")]
use crate::chrome;
use crate::datadir;
use crate::files;
use crate::folder_lock::{self, FolderLock};
use crate::leaving::{self, Attempt, Leaving, Way};
use crate::moving::{self, Errand, NOTHING_TO_HAND_OVER};
use crate::portable::{self, MAX_SAVE_BYTES, WORKSPACE_EXTENSION};
#[cfg(any(target_os = "macos", infall_updater))]
use crate::question;
use crate::rename;
use crate::sending::{self, Answer, NoAnswer, Sender, Sending};
use crate::server_version::{self, Standing};
use crate::transfer::{self, Upload};
use crate::update;
use crate::webui;
use crate::workspaces::{self, Entry, FilesSummary, Kind, Registry};

const SWITCH_WORKSPACE: &str = "switch-workspace";
const RUNNER_SETTINGS: &str = "runner-settings";
const QUIT: &str = "quit";
#[cfg(infall_updater)]
const CHECK_UPDATES: &str = "check-updates";
#[cfg(infall_updater)]
const BETA_UPDATES: &str = "beta-updates";
const UNDO: &str = "undo";
const REDO: &str = "redo";

/// How long quitting waits for Runs, `claude` and the embedded server to stop.
const EXIT_BUDGET: Duration = Duration::from_secs(4);

/// How long a start waits for a copy of the app that is ending to let the data folder go.
/// After a restart that copy only has to exit; one that was quit just before may still use
/// its whole `EXIT_BUDGET`.
const HANDOVER: Duration = Duration::from_secs(5);

/// Whether the Runner settings window is open, for those who wait for it to close.
#[derive(Default)]
struct SettingsWindow {
    open: Mutex<bool>,
    changed: Condvar,
}

impl SettingsWindow {
    fn set(&self, open: bool) {
        *self.open.lock().unwrap() = open;
        self.changed.notify_all();
    }

    /// Returns when the window is closed, or when `cancel` is set.
    fn wait_closed(&self, cancel: Option<&infall_runner::Cancel>) {
        let mut open = self.open.lock().unwrap();
        while *open && !cancel.is_some_and(|c| c.is_cancelled()) {
            open = self
                .changed
                .wait_timeout(open, Duration::from_millis(100))
                .unwrap()
                .0;
        }
    }
}

/// The run in progress, if any: one at a time per window, and there is one window.
#[derive(Default, Clone)]
struct ActiveRun(Arc<Mutex<Option<(String, Cancel)>>>);

impl ActiveRun {
    fn cancel(&self) {
        if let Some((_, cancel)) = self.0.lock().unwrap().as_ref() {
            cancel.cancel();
        }
    }

    fn is_idle(&self) -> bool {
        self.0.lock().unwrap().is_none()
    }
}

/// Frees the slot when the run's thread is done, however it ends.
struct RunSlot(ActiveRun);

impl Drop for RunSlot {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap() = None;
    }
}

/// The Workspace the main window shows.
struct OpenWorkspace {
    id: String,
    /// Which main window shows it: a window closed earlier must not end what a later one
    /// shows when its last event comes in late.
    generation: u64,
    /// What its Run approvals are remembered under, and how the approval window names it.
    approvals: infall_runner::Workspace,
}

/// The server of the open Local Workspace, and the one still stopping, if any.
#[derive(Default)]
struct Embedded {
    server: Option<LocalServer>,
    stopping: Option<JoinHandle<()>>,
}

struct AppState {
    /// The data folder is this copy's alone (`folder_lock`) for as long as the app runs.
    _data_folder: FolderLock,
    /// The origin the bridge is granted to, in this run of the app: set once, never
    /// changed. A grant cannot be taken back, so a Workspace on another origin is opened by
    /// starting the app again (see `open_workspace`).
    granted: Mutex<Option<String>>,
    /// Held only by the bridge script; see `bridge::check_caller`.
    bridge_key: String,
    run: ActiveRun,
    /// When a blocked navigation last opened the system browser (ms since the epoch).
    last_external: AtomicU64,
    runner_settings: Arc<SettingsWindow>,
    /// The Workspace the main window shows (see `open_main`).
    open: Mutex<Option<OpenWorkspace>>,
    main_windows: AtomicU64,
    /// The attempt to leave the open Workspace, if one is on (`may_leave`).
    leaving: Leaving,
    /// Held while a Workspace is being opened: one at a time.
    opening: tauri::async_runtime::Mutex<()>,
    embedded: Mutex<Embedded>,
    /// Said once on the start screen: why the app came back to it.
    notice: Mutex<Option<String>>,
    /// The automatic backups being made, by Workspace id (see `back_up`).
    backups: Mutex<HashMap<String, JoinHandle<()>>>,
    /// Whether a save or open dialog is showing: one at a time.
    dialog: AtomicBool,
    /// The file the main window's page is sending for `saveBinaryFile` or `openExternally`,
    /// until it is saved or opened. One at a time; forgotten when the page goes away.
    upload: Mutex<Option<Upload>>,
    /// The Workspace file of a move that is being sent (`sendMove`): one at a time. Stopped
    /// when the page goes away, unless the whole file has gone.
    sender: Sender,
    /// The folders the main window's page picked (`pickFolder`); forgotten when it goes away.
    folders: Mutex<files::Folders>,
    /// The AI sidebar's Conversations' files and folders (desktop.md, M21); forgotten, and
    /// their files deleted, when the main window closes and when the app starts.
    conversations: Mutex<Conversations>,
    /// A file the page is copying into a Conversation (`addFile`), until it is written.
    ai_upload: Mutex<Option<AiUpload>>,
    /// When a PDF was last handed to the system's viewer (ms since the epoch).
    last_viewer: AtomicU64,
    /// The version of Infall downloaded and ready to install, if any (only a build with the
    /// updater ever has one).
    update: Mutex<update::Ready<UpdatePackage>>,
    /// Where the main window's page hears whether the window is fullscreen
    /// (`window_fullscreen`), and what it was last told; replaced by the next page's,
    /// forgotten when the window closes.
    fullscreen: Mutex<Option<FullscreenWatch>>,
    /// Where the traffic lights should move to, for the runtime plugin that moves them
    /// (`chrome_scale`, `chrome::Inset`).
    #[cfg(target_os = "macos")]
    lights: chrome::Pending,
}

/// The Claude sessions that read the Member's files (desktop.md, M21), kept in the app's
/// config directory.
struct HeldState(Mutex<HeldSessions>);

/// The file in the app's config directory that lists them.
const HELD_SESSIONS_FILE: &str = "claude-held-sessions.json";

/// A file on its way into a Conversation's folder.
struct AiUpload {
    /// The page it was begun for (`Conversations::page`).
    page: u64,
    conversation: String,
    name: String,
    upload: Upload,
}

/// The bridge script's channel for the main window's fullscreen state.
struct FullscreenWatch {
    channel: Channel<bool>,
    said: bool,
}

impl AppState {
    /// The state of a copy that has the data folder to itself. Making it deletes what an
    /// earlier run left of the Conversations' files, so it takes the lock, and keeps it until
    /// the process ends.
    fn new(data_folder: FolderLock) -> AppState {
        AppState {
            _data_folder: data_folder,
            granted: Mutex::new(None),
            bridge_key: random_key(),
            run: ActiveRun::default(),
            last_external: AtomicU64::new(0),
            runner_settings: Arc::default(),
            open: Mutex::new(None),
            main_windows: AtomicU64::new(0),
            leaving: Leaving::default(),
            opening: tauri::async_runtime::Mutex::new(()),
            embedded: Mutex::default(),
            notice: Mutex::new(None),
            backups: Mutex::default(),
            dialog: AtomicBool::new(false),
            upload: Mutex::new(None),
            sender: Sender::default(),
            folders: Mutex::default(),
            // Deletes what an earlier run of the app left there.
            conversations: Mutex::new(Conversations::new(
                infall_claude_driver::default_work_root().join("conversations"),
            )),
            ai_upload: Mutex::new(None),
            last_viewer: AtomicU64::new(0),
            update: Mutex::default(),
            fullscreen: Mutex::new(None),
            #[cfg(target_os = "macos")]
            lights: chrome::Pending::default(),
        }
    }

    /// Starts stopping the embedded server, if one runs; `stopped` waits for it.
    fn begin_stop(&self) {
        let mut embedded = self.embedded.lock().unwrap();
        if let Some(server) = embedded.server.take() {
            let previous = embedded.stopping.take();
            embedded.stopping = Some(tauri::async_runtime::spawn(async move {
                if let Some(previous) = previous {
                    let _ = previous.await;
                }
                server.stop().await;
            }));
        }
    }

    async fn stopped(&self) {
        let stopping = self.embedded.lock().unwrap().stopping.take();
        if let Some(stopping) = stopping {
            let _ = stopping.await;
        }
    }

    fn open_id(&self) -> Option<String> {
        self.open
            .lock()
            .unwrap()
            .as_ref()
            .map(|open| open.id.clone())
    }
}

/// The Runner. Managed on its own because it needs the app's config directory, which is
/// only known once the app is being set up.
type RunnerState = Arc<Runner>;

fn runner(app: &AppHandle) -> RunnerState {
    app.state::<RunnerState>().inner().clone()
}

/// The list of Workspaces. Managed on its own for the same reason; the lock keeps two
/// changes to the file from overlapping.
struct Workspaces {
    registry: Arc<Mutex<Registry>>,
    data_dir: PathBuf,
    /// The app's cache folder: the PDFs handed to the system's viewer (`files`).
    cache_dir: PathBuf,
    /// The unpacked web UI, once a Local Workspace has needed it.
    web_dir: OnceLock<PathBuf>,
}

fn workspaces(app: &AppHandle) -> State<'_, Workspaces> {
    app.state::<Workspaces>()
}

fn random_key() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The app's configuration (tauri.conf.json), with the updater's key and feed filled in when
/// this build has an updater.
fn context() -> tauri::Context<Wry> {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(infall_updater)]
    updating::configure(&mut context);
    context
}

/// The app's data folders: the roaming one, and the local one where the Workspaces are. They
/// are two only on Windows.
fn data_folders(app: &AppHandle) -> Result<(PathBuf, PathBuf), &'static str> {
    let roaming = app
        .path()
        .app_data_dir()
        .map_err(|_| "the app has no data directory")?;
    let local = if cfg!(windows) {
        app.path()
            .app_local_data_dir()
            .map_err(|_| "the app has no local data directory")?
    } else {
        roaming.clone()
    };
    Ok((roaming, local))
}

/// Everything the app does as it starts; Tauri calls it once its event loop runs. First, and
/// before anything reads, moves, sweeps or writes a file of the app's, the folder the
/// Workspaces are in becomes this copy's alone (`folder_lock`). When it does not, this copy
/// says why and ends without touching anything. Nothing belongs in this function but that
/// choice: what a start does goes into [`start`], which cannot be called without the lock.
///
/// Not before the event loop runs: on Linux, GTK's main loop belongs to this thread from
/// `build` on, so a message shown before `run` would never appear, and never be answered.
fn set_up(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let (_, folder) = data_folders(&handle)?;
    folder_lock::start_alone(
        &folder,
        HANDOVER,
        |lock| start(app, lock),
        |not_taken| {
            let (title, text) = not_taken.message(&folder);
            refuse_to_start(&handle, title, text);
            Ok(())
        },
    )
}

/// Says why this copy does not start, and ends it once that was read, or if it cannot be said.
fn refuse_to_start(app: &AppHandle, title: &'static str, text: String) {
    /// Ends the app when it is dropped: after the answer, and also when none can come.
    struct Ends(AppHandle);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.exit(0);
        }
    }
    eprintln!("Infall: {text}");
    let ends = Ends(app.clone());
    let read = move |_| drop(ends);
    say(app, title, text, rfd::MessageButtons::Ok, read);
}

/// The start of a copy that has the data folder to itself: the state first, then what sweeps,
/// moves and reads the app's files, then the first window.
fn start(app: &mut tauri::App, lock: FolderLock) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(AppState::new(lock));
    let handle = app.handle().clone();
    // Moves the main window's traffic lights when its page's interface scale changes.
    #[cfg(target_os = "macos")]
    app.wry_plugin(chrome::Inset(handle.state::<AppState>().lights.clone()));
    // The Runner keeps its settings and the remembered approvals in the app's own
    // config directory, and the list of Workspaces is kept there too; Local
    // Workspaces live in the data directory. Without them there is nowhere safe to
    // keep any of it: no fallback.
    let config = handle
        .path()
        .app_config_dir()
        .map_err(|_| "the app has no config directory")?;
    // Windows: Local Workspaces live in the local (non-roaming) data folder since
    // 0.9.0; those an earlier version kept in the roaming one are moved across now,
    // and any that cannot be are used from where they are (see `datadir`).
    let (roaming, local) = data_folders(&handle)?;
    // The folders named after the identifier before the rename: what they hold moves
    // into these, on the first start that finds them (see `rename`). Before anything
    // reads these folders, and before any web view opens its storage.
    let identifier = handle.config().identifier.clone();
    // macOS keeps the web view's own storage (the page's settings) apart.
    let webkit = cfg!(target_os = "macos")
        .then(|| handle.path().home_dir().ok())
        .flatten()
        .map(|home| home.join("Library").join("WebKit"))
        .map(|kit| (kit.join(rename::OLD_IDENTIFIER), kit.join(&identifier)));
    let pairs: Vec<(PathBuf, PathBuf)> = [&config, &roaming, &local]
        .into_iter()
        .filter_map(|new| Some((rename::old_folder(new, &identifier)?, new.clone())))
        .chain(webkit)
        .collect();
    let renamed = rename::move_app_folders(&pairs, &config);
    let mut notice = renamed.notice();
    // Where a Workspace that could not be moved is used from, after the new folders.
    let mut older: Vec<PathBuf> = [&roaming, &local]
        .into_iter()
        .filter_map(|new| rename::old_folder(new, &identifier))
        .collect();
    older.dedup();
    let (data, legacy) = datadir::choose(roaming, local);
    if let Some(old) = &legacy {
        let moved = datadir::move_workspaces(old, &data);
        notice = notice.or(moved.notice(old, &data));
    }
    if notice.is_some() {
        *handle.state::<AppState>().notice.lock().unwrap() = notice;
    }
    let legacy: Vec<PathBuf> = legacy.into_iter().chain(older).collect();
    // PDFs handed to the system's viewer are temporary: none outlives a run of the app.
    let cache = handle
        .path()
        .app_cache_dir()
        .unwrap_or_else(|_| data.join("cache"));
    files::clear_viewer_files(&cache);
    app.manage(HeldState(Mutex::new(HeldSessions::load(
        config.join(HELD_SESSIONS_FILE),
    ))));
    app.manage::<RunnerState>(Arc::new(Runner::new(
        infall_runner::Options::from_process_env(config.clone()),
    )));
    #[cfg(infall_updater)]
    updating::at_start(&handle, config.clone());
    let registry = Registry::with_legacy(config, data.clone(), legacy);
    // What a move cut short left behind, and moves no page took within a week.
    registry.sweep_moves();
    registry.prune_moves(now_ms() as i64);
    registry.write_notes();
    app.manage(Workspaces {
        registry: Arc::new(Mutex::new(registry)),
        data_dir: data,
        cache_dir: cache,
        web_dir: OnceLock::new(),
    });
    build_menu(&handle)?;
    #[cfg(target_os = "macos")]
    {
        let app = handle.clone();
        crate::quitting::asks_first(move || ends_at_once(&app));
    }
    // Always the start screen, except just after the app started itself again to
    // open a Workspace: then that Workspace, without a second click.
    // A list that cannot be read is said by the start screen, which asks for it.
    let next = workspaces(&handle)
        .registry
        .lock()
        .unwrap()
        .take_open_next()
        .unwrap_or(None);
    match next {
        Some(entry) => {
            tauri::async_runtime::spawn(async move {
                if let Err(notice) = open_workspace(&handle, entry).await {
                    let _ = open_setup(&handle, Some(notice));
                }
            });
        }
        None => open_setup(&handle, None)?,
    }
    Ok(())
}

pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(infall_updater)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    let app = builder
        .invoke_handler(tauri::generate_handler![
            start_view,
            workspace_create,
            workspace_connect,
            workspace_open,
            workspace_rename,
            workspace_remove,
            workspace_export,
            workspace_import,
            workspace_reveal,
            workspace_move,
            workspace_move_cancel,
            update_view,
            update_install,
            claude_status,
            claude_send,
            claude_cancel,
            switch_workspace,
            leaving_said,
            save_file,
            print_page,
            undo_state,
            window_fullscreen,
            chrome_scale,
            move_handover,
            move_file_chunk,
            move_send,
            move_send_stop,
            move_done,
            save_binary_begin,
            save_binary_chunk,
            save_binary_finish,
            pick_folder,
            folder_file_chunk,
            open_external_finish,
            ai_file_begin,
            ai_file_chunk,
            ai_file_finish,
            ai_file_remove,
            ai_folder_open,
            ai_folder_close,
            ai_forget,
            runner_status,
            runner_configure,
            runner_run,
            runner_start,
            runner_cancel,
            approval_view,
            approval_decide,
            runner_settings_view,
            runner_settings_save,
            runner_settings_change,
            runner_settings_forget,
            runner_settings_close
        ])
        .setup(set_up)
        .on_menu_event(|app, event| match event.id().as_ref() {
            SWITCH_WORKSPACE => leave(app, Way::Switch, switch),
            RUNNER_SETTINGS => {
                let _ = open_runner_settings(app);
            }
            #[cfg(infall_updater)]
            CHECK_UPDATES => updating::check_from_menu(app),
            #[cfg(infall_updater)]
            BETA_UPDATES => updating::beta_toggled(app),
            UNDO => page_step(app, Step::Undo),
            REDO => page_step(app, Step::Redo),
            QUIT => quit(app),
            _ => {}
        })
        .build(context())
        .expect("the Infall desktop app could not start");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Leave no `claude`, no Run and no embedded server behind: stop them all at
            // once, then wait (within the budget) for the processes and the server to go.
            let deadline = Instant::now() + EXIT_BUDGET;
            // A copy that did not start has nothing to stop.
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            // First: it is at once, and the list says what became of the move before the end.
            state.sender.stop(None);
            state.begin_stop();
            let run = state.run.clone();
            run.cancel();
            let runner = app.try_state::<RunnerState>().map(|r| r.inner().clone());
            if let Some(runner) = &runner {
                runner.cancel_all();
            }
            if let Some(ws) = app.try_state::<Workspaces>() {
                files::clear_viewer_files(&ws.cache_dir);
            }
            let busy = || !run.is_idle() || runner.as_ref().is_some_and(|r| !r.is_idle());
            while busy() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let stopping = state.embedded.lock().unwrap().stopping.take();
            if let Some(stopping) = stopping {
                // At least a moment, even when the Runs took the whole budget.
                let left = deadline
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(500));
                // The timeout is made inside the runtime: its timer needs one, and this
                // callback runs on the main thread, outside it.
                tauri::async_runtime::block_on(async move {
                    let _ = tokio::time::timeout(left, stopping).await;
                });
            }
        }
    });
}

/// The menu on Linux, a bar in every window. GTK draws most of the predefined items of the
/// menu below greyed out (Quit among them), and its copy and paste items do nothing without
/// a library that fakes key presses: so only the app's own two items, and a Quit that works.
/// Copy and paste work from the keyboard and the page's own context menu. Since M15 also an
/// Edit menu with the app's own Undo and Redo (see `EditMenu`).
#[cfg(target_os = "linux")]
fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let switch = MenuItemBuilder::with_id(SWITCH_WORKSPACE, "Switch Workspace…").build(app)?;
    let runner_settings =
        MenuItemBuilder::with_id(RUNNER_SETTINGS, "Runner settings…").build(app)?;
    let quit = MenuItemBuilder::with_id(QUIT, "Quit")
        .accelerator("Ctrl+Q")
        .build(app)?;
    let app_menu = SubmenuBuilder::new(app, "Infall")
        .item(&switch)
        .item(&runner_settings);
    #[cfg(infall_updater)]
    let app_menu = updating::menu_items(app, app_menu)?;
    let app_menu = app_menu.separator().item(&quit).build()?;
    let edit = EditMenu::build(app, |edit| edit)?;
    app.set_menu(MenuBuilder::new(app).item(&app_menu).item(&edit).build()?)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let switch = MenuItemBuilder::with_id(SWITCH_WORKSPACE, "Switch Workspace…").build(app)?;
    let runner_settings =
        MenuItemBuilder::with_id(RUNNER_SETTINGS, "Runner settings…").build(app)?;
    let title = match cfg!(target_os = "macos") {
        true => "Quit Infall",
        false => "Quit",
    };
    let quit = MenuItemBuilder::with_id(QUIT, title)
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;
    let app_menu = SubmenuBuilder::new(app, "Infall").about(None);
    #[cfg(infall_updater)]
    let app_menu = updating::menu_items(app, app_menu)?;
    let app_menu = app_menu
        .separator()
        .item(&switch)
        .item(&runner_settings)
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        // Not the system's own item, which ends the app at once: the page may have something
        // typed in it.
        .item(&quit)
        .build()?;
    // Without an Edit menu, copy and paste shortcuts do nothing on macOS. Undo and Redo: see
    // `EditMenu`.
    let edit = EditMenu::build(app, |edit| {
        edit.separator().cut().copy().paste().select_all()
    })?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .fullscreen()
        .close_window()
        .build()?;
    let menu = MenuBuilder::new(app)
        .items(&[&app_menu, &edit, &window])
        .build()?;
    app.set_menu(menu)?;
    Ok(())
}

/// The start screen (desktop/ui/index.html): every Workspace, signing in to a Team
/// Workspace, making a Local one. `notice` is what it says first (`start_view`), when the
/// app came back to it because something failed.
fn open_setup(app: &AppHandle, notice: Option<String>) -> tauri::Result<()> {
    let said = notice.is_some();
    if said {
        *app.state::<AppState>().notice.lock().unwrap() = notice;
    }
    if let Some(window) = app.get_webview_window(SETUP_WINDOW) {
        // Its page may have loaded, and asked, before there was anything to say.
        if said {
            window.eval("window.dispatchEvent(new Event('infall-notice'))")?;
        }
        return window.set_focus();
    }
    local_window(app, SETUP_WINDOW, "index.html")
        .title("Infall")
        .inner_size(920.0, 640.0)
        .min_inner_size(720.0, 560.0)
        .resizable(true)
        .build()?;
    Ok(())
}

fn is_local_asset(url: &Url) -> bool {
    // Windows and Android serve the app's own files from http(s)://tauri.localhost.
    url.host_str() == Some("tauri.localhost")
}

/// The main window: shows the Workspace at `origin`, and nothing else. It starts at
/// `start`, a page of that origin: the origin itself for a Team Workspace, the embedded
/// server's entry URL for a Local one. That URL carries the key that signs the Member in;
/// it is given to this window and to nothing else, and never written anywhere.
fn open_main(app: &AppHandle, entry: &Entry, origin: &str, start: &str) -> tauri::Result<()> {
    let state = app.state::<AppState>();
    let start = Url::parse(start)
        .ok()
        .filter(|url| address::same_origin(url, origin))
        .ok_or(tauri::Error::InvalidWebviewUrl("workspace address"))?;

    let mut granted = state.granted.lock().unwrap();
    match granted.as_deref() {
        Some(previous) if previous == origin => {}
        // `open_workspace` starts the app again rather than come here.
        Some(_) => return Err(tauri::Error::InvalidWebviewUrl("workspace address")),
        None => {
            // The only access remote content gets: the bridge commands, for pages of this
            // one origin, in this one window. (Tauri checks the calling page's URL against
            // it on every call; a call from any other origin, or for any other command, is
            // refused.) For the Runner that is: read its status, ask for the settings
            // window, ask for a Run, cancel it. The commands that choose an interpreter or
            // approve code are not in this list.
            app.add_capability(
                CapabilityBuilder::new("infall-bridge")
                    .remote(format!("{origin}/*"))
                    .window(MAIN_WINDOW)
                    .permission("allow-claude-status")
                    .permission("allow-claude-send")
                    .permission("allow-claude-cancel")
                    .permission("allow-runner-status")
                    .permission("allow-runner-configure")
                    .permission("allow-runner-run")
                    // A Run that names its language and environment (M19, M19b). A new
                    // command, so that an app from before it has none: a page that needs it
                    // finds `runner.start` missing there and refuses, instead of an old app
                    // running Julia code as Python.
                    .permission("allow-runner-start")
                    .permission("allow-runner-cancel")
                    .permission("allow-switch-workspace")
                    // Whether something typed would be lost, when the app asks before it leaves
                    // the Workspace. It counts only then.
                    .permission("allow-leaving-said")
                    // Saving an export where the Member chooses, in the system's dialog, and
                    // printing the page (macOS; see `bridge::OWN_PRINT`).
                    .permission("allow-save-file")
                    .permission("allow-print-page")
                    // What the page's Undo and Redo would do, for the Edit menu (M15).
                    .permission("allow-undo-state")
                    // Whether the window is fullscreen (macOS then hides the traffic lights
                    // the top bar leaves room for): read only, nothing about the window changes.
                    .permission("allow-window-fullscreen")
                    // The page's interface scale (macOS): the traffic lights move up or down
                    // with the row they sit in, within the setting's range; nothing else.
                    .permission("allow-chrome-scale")
                    // Moving a Local Workspace onto this server: what is being moved, its
                    // file (given to the page, or sent by the app to this server alone), and
                    // that the server has it (M18). Each answers only the page of a server a
                    // move is pending to.
                    .permission("allow-move-handover")
                    .permission("allow-move-file-chunk")
                    .permission("allow-move-send")
                    .permission("allow-move-send-stop")
                    .permission("allow-move-done")
                    // Saving a file the page made (an image, a Workspace file) where the
                    // Member chooses (M18).
                    .permission("allow-save-binary-begin")
                    .permission("allow-save-binary-chunk")
                    .permission("allow-save-binary-finish")
                    // PDFs (M19): a folder the Member picks in the system's dialog and the PDFs
                    // inside it, read through a token (never a path); a PDF the page hands over,
                    // opened in the system's viewer. `openExternally` sends its bytes with the
                    // two `save_binary_*` commands above.
                    .permission("allow-pick-folder")
                    .permission("allow-folder-file-chunk")
                    .permission("allow-open-external-finish")
                    // Files and a folder for an AI Conversation (M21): bytes the page copies in,
                    // and a folder only the system's dialog chooses; the page never names a path
                    // and is never told one.
                    .permission("allow-ai-file-begin")
                    .permission("allow-ai-file-chunk")
                    .permission("allow-ai-file-finish")
                    .permission("allow-ai-file-remove")
                    .permission("allow-ai-folder-open")
                    .permission("allow-ai-folder-close")
                    .permission("allow-ai-forget")
                    // The top bar's first row is the window's title bar (macOS has none of
                    // its own, see below): pressing on an empty part of it moves the window,
                    // a double click zooms it. Nothing else about the window is reachable.
                    .permission("core:window:allow-start-dragging")
                    .permission("core:window:allow-internal-toggle-maximize"),
            )?;
            *granted = Some(origin.to_owned());
        }
    }
    drop(granted);

    let script = bridge::script(
        origin,
        &app.package_info().version.to_string(),
        &state.bridge_key,
    );
    let nav_origin = origin.to_owned();
    let page_origin = origin.to_owned();
    state.leaving.opens();
    let new_window_app = app.clone();
    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::External(start))
        .title(crate::chrome::MAIN_TITLE)
        .inner_size(1280.0, 860.0)
        .min_inner_size(900.0, 600.0)
        // Runs in the main frame only, before the page's own scripts.
        .initialization_script(script)
        // A navigation can be started by a script in any frame — including a Visual in its
        // sandbox — and looks the same as one the Member started. So another site is simply
        // not shown, and nothing is opened: only a link the Member clicks (`target="_blank"`,
        // below; a sandboxed frame cannot open windows) reaches the system browser.
        .on_navigation(move |url| {
            matches!(address::navigation(url, &nav_origin), Navigation::Allow)
        })
        // Links that ask for a new window (`target="_blank"`) go to the system browser.
        .on_new_window(move |url, _| {
            open_externally(&new_window_app, &url, true);
            NewWindowResponse::Deny
        })
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let leaving = &window.state::<AppState>().leaving;
                if payload.url().as_str() == EMPTY_PAGE {
                    leaving.gone();
                } else if address::same_origin(payload.url(), &page_origin) {
                    leaving.loaded();
                }
            }
            // A page that is going away cannot receive the rest of its run, and a Run it
            // asked for must not go on (or wait for approval) behind its back.
            if payload.event() == PageLoadEvent::Started {
                // And a file it was sending will never be finished; the folders it picked are
                // not the next page's.
                *window.state::<AppState>().upload.lock().unwrap() = None;
                // Nor hear of the file the app sends for it.
                window.state::<AppState>().sender.stop(None);
                window.state::<AppState>().folders.lock().unwrap().clear();
                // Nor are its Conversations' files, folders and marks (M21): the next page
                // starts with none, and the files are deleted.
                *window.state::<AppState>().ai_upload.lock().unwrap() = None;
                window
                    .state::<AppState>()
                    .conversations
                    .lock()
                    .unwrap()
                    .forget_all();
                // (The fullscreen channel is not dropped here: the next page's bridge script
                // asks for its own at once, and its call can arrive before this event does.
                // Its call replaces the old channel, which only ever says one bool.)
                window.state::<AppState>().run.cancel();
                window.state::<RunnerState>().cancel_all();
                // Its steps went with it.
                EditMenu::page_said(window.app_handle(), UndoSteps::default());
            }
        });
    // On macOS the page draws the title bar: its top row (36px at 100 %, 36px × the page's
    // interface scale in points, since the scale is CSS zoom) holds the traffic lights,
    // centred in that row (18 × scale down) with the first circle 13pt in; the web UI leaves
    // room for them. x is the close button's left edge: 13 - 1 for the button frame, at every
    // scale. y is not the buttons' top: tao (`inset_traffic_lights`) makes the title bar's
    // container 14 + y tall (the button's height plus y) and moves the buttons sideways only,
    // so they keep the place AppKit gave them, measured up from the container's bottom: 9pt
    // on macOS 26 (in its 32pt bar). Their centre is then (14 + y) - 9 - 7 = y - 2 from the
    // top: y = 18 × scale + 2 (`bridge::traffic_light_y`), 20 at 100 %.
    // The scale is the page's own setting, in its storage: the window is built with the one
    // this Workspace's page last said (`chrome::remembered`), and the page says it again as it
    // starts and whenever it changes (`chrome_scale`), which moves the lights through tao's
    // stored inset (`chrome::Inset`). tao applies that inset again on every draw of its view,
    // after a title change and after leaving fullscreen (AppKit puts the buttons back on
    // resize and when fullscreen ends), always the latest value: a scale changed while
    // fullscreen holds once the window leaves it.
    #[cfg(target_os = "macos")]
    let builder = {
        let scale = app
            .path()
            .app_config_dir()
            .map(|config| chrome::remembered(&config, &entry.id))
            .unwrap_or(1.0);
        builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(
                bridge::TRAFFIC_LIGHT_X,
                bridge::traffic_light_y(scale),
            ))
    };
    // The web inspector exists in debug builds only (the `devtools` feature is off).
    #[cfg(debug_assertions)]
    let builder = builder.devtools(true);
    let window = builder.build()?;

    // Which main window this is: a window closed earlier must not end what a later one
    // shows when its last event comes in late.
    let generation = state.main_windows.fetch_add(1, Ordering::Relaxed) + 1;
    *state.open.lock().unwrap() = Some(OpenWorkspace {
        id: entry.id.clone(),
        generation,
        approvals: infall_runner::Workspace {
            key: entry.approvals_key(),
            name: entry.approvals_name(),
        },
    });

    let run = state.run.clone();
    let runs = runner(app);
    let closed_app = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(focused) = event {
            EditMenu::main_focused(&closed_app, *focused);
        }
        // Entering or leaving fullscreen resizes the window, however it was asked for (the
        // green button too): the state is read again then, and the page told if it changed.
        // On macOS tao sends one last resize after the transition's end
        // (`windowDidEnterFullScreen:`, `windowDidExitFullScreen:`), so a stale reading
        // during the animation is put right.
        if matches!(event, WindowEvent::Resized(_)) {
            tell_fullscreen(&closed_app);
        }
        // Nothing is ended yet: the person may stay.
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            leave(&closed_app, Way::Window, |app, attempt| {
                let_go(app, attempt);
            });
        }
        if matches!(event, WindowEvent::Destroyed) {
            run.cancel();
            runs.cancel_all();
            closed_app.state::<AppState>().sender.stop(None);
            EditMenu::page_said(&closed_app, UndoSteps::default());
            *closed_app.state::<AppState>().upload.lock().unwrap() = None;
            *closed_app.state::<AppState>().fullscreen.lock().unwrap() = None;
            closed_app
                .state::<AppState>()
                .folders
                .lock()
                .unwrap()
                .clear();
            // The Conversations go with the window, and their files are deleted.
            *closed_app.state::<AppState>().ai_upload.lock().unwrap() = None;
            closed_app
                .state::<AppState>()
                .conversations
                .lock()
                .unwrap()
                .forget_all();
            // The Workspace is left: its server stops.
            let state = closed_app.state::<AppState>();
            let mut open = state.open.lock().unwrap();
            if open.as_ref().is_some_and(|o| o.generation == generation) {
                *open = None;
                drop(open);
                state.begin_stop();
            }
        }
    });
    Ok(())
}

/// A window of the app's own local UI (desktop/ui): bundled files, no remote content, and
/// nowhere else to go.
fn local_window<'a>(
    app: &'a AppHandle,
    label: &str,
    file: &str,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(file.into()))
        .on_navigation(|url| matches!(url.scheme(), "tauri" | "about") || is_local_asset(url))
        .on_new_window(|_, _| NewWindowResponse::Deny)
}

/// The Runner settings window: which Python, which folder, environments and languages.
fn open_runner_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW) {
        return window.set_focus();
    }
    let open = app.state::<AppState>().runner_settings.clone();
    open.set(true);
    let built = local_window(app, SETTINGS_WINDOW, "runner.html")
        .title("Runner settings")
        .inner_size(680.0, 760.0)
        .min_inner_size(520.0, 460.0)
        .build();
    match built {
        Ok(window) => {
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::Destroyed) {
                    open.set(false);
                }
            });
            Ok(())
        }
        Err(error) => {
            open.set(false);
            Err(error)
        }
    }
}

/// The app's two Runner windows, as the Runner asks for them (from its own thread).
struct RunnerWindows(AppHandle);

impl infall_runner::Ui for RunnerWindows {
    fn configure(&self, cancel: &infall_runner::Cancel) {
        if open_runner_settings(&self.0).is_ok() {
            self.0
                .state::<AppState>()
                .runner_settings
                .wait_closed(Some(cancel));
        }
    }

    /// The approval window for one question. Its label carries the ticket, and that is the
    /// only question it can answer. Closing it is "Don't run".
    fn show_approval(&self, ticket: u64) -> bool {
        let built = local_window(&self.0, &bridge::approval_window(ticket), "approval.html")
            .title("Run this code on your computer?")
            .inner_size(820.0, 760.0)
            .min_inner_size(560.0, 480.0)
            .always_on_top(true)
            .center()
            .build();
        let Ok(window) = built else {
            return false;
        };
        let runs = runner(&self.0);
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                runs.approval_closed(ticket);
            }
        });
        let _ = window.set_focus();
        true
    }

    fn close_approval(&self, ticket: u64) {
        if let Some(window) = self.0.get_webview_window(&bridge::approval_window(ticket)) {
            let _ = window.destroy();
        }
    }
}

/// Opens `url` in the system browser, at most once every two seconds.
fn open_externally(app: &AppHandle, url: &Url, throttle: bool) {
    if !address::may_open_externally(url) {
        return;
    }
    if throttle {
        let now = now_ms();
        let last = &app.state::<AppState>().last_external;
        let previous = last.load(Ordering::Relaxed);
        if now.saturating_sub(previous) < 2000
            || last
                .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
    }
    // Handed to the operating system as one argument; no shell is involved.
    let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
}

// ---- leaving a Workspace (docs/specs/desktop.md, "Leaving with something typed") ---------
//
// Every way out of the open Workspace comes through `may_leave`: closing its window, quitting,
// "Switch Workspace…" (and `infallDesktop.switchWorkspace`), "Restart to update". Only then is
// anything ended: a person who stays has everything as it was, a Run that goes on included.

/// What the main window shows before it is closed, so that the old page ends in order, with the
/// events a page gets before it goes, and its connection with it. wry holds on to a closed web
/// view, and then it is up to the system whether the page in it runs on.
const EMPTY_PAGE: &str = "about:blank";

/// Whether the open Workspace may be left: asks its page, which finishes what leaving saves, and
/// the person when something typed would be lost. `None` when they stay, and when an attempt is
/// on already, which decides. Keep what it returns until the Workspace is left. Blocking, so
/// never on the main thread.
fn may_leave(app: &AppHandle, way: Way) -> Option<Attempt> {
    let state = app.state::<AppState>();
    let Some(attempt) = state.leaving.begin() else {
        // The question may be behind something, or its window minimised.
        if state.leaving.is_asking() {
            bring_forward(app);
        }
        return None;
    };
    let ask = |ticket| {
        let origin = state.granted.lock().unwrap().clone();
        let Some((main, origin)) = app.get_webview_window(MAIN_WINDOW).zip(origin) else {
            return false;
        };
        // Any other page (none yet, or the web view's own about an error) has nothing typed.
        let ours = main
            .url()
            .is_ok_and(|url| address::same_origin(&url, &origin));
        ours && main.eval(leaving::page_script(ticket)).is_ok()
    };
    let person = |unsaved| goes_on(app, leaving::question(way, unsaved));
    let left = attempt.may_leave(leaving::ANSWER, ask, person);
    left.then_some(attempt)
}

/// Asks the person, over the main window and in front of everything; `Some(false)` when they
/// stay, `None` when the system closed the question before they answered (macOS, when something
/// asks the app to quit). When it cannot be asked, the app closes all the same.
fn goes_on(app: &AppHandle, question: leaving::Question) -> Option<bool> {
    bring_forward(app);
    let goes = asks(app, question);
    if goes != Some(true) {
        // A Run that waits for approval still does.
        approvals_on_top(app, true);
    }
    goes
}

/// On macOS the first button is the one Return presses, and rfd says which it was.
#[cfg(target_os = "macos")]
fn asks(app: &AppHandle, ask: leaving::Question) -> Option<bool> {
    let buttons = rfd::MessageButtons::OkCancelCustom(ask.stay.into(), ask.go.clone());
    let (answer, person) = std::sync::mpsc::channel();
    say(app, ask.title, ask.text, buttons, move |said| {
        let _ = answer.send(question::was_answered(&said).then(|| question::goes(&ask.go, &said)));
    });
    person.recv().unwrap_or(Some(true))
}

/// On Linux rfd does not say it (see `question`): a dialog of the app's own.
#[cfg(target_os = "linux")]
fn asks(app: &AppHandle, ask: leaving::Question) -> Option<bool> {
    let (answer, person) = std::sync::mpsc::channel();
    let over = app.clone();
    let _ = app.run_on_main_thread(move || {
        let main = over.get_webview_window(MAIN_WINDOW);
        let window = main.and_then(|main| main.gtk_window().ok());
        crate::quitting::asks(window.as_ref(), &ask, answer);
    });
    Some(person.recv().unwrap_or(true))
}

/// On Windows rfd's buttons are "OK" and "Cancel", and Enter would press the first.
#[cfg(windows)]
fn asks(app: &AppHandle, ask: leaving::Question) -> Option<bool> {
    let window = app.get_webview_window(MAIN_WINDOW);
    let window = window.and_then(|main| main.hwnd().ok());
    let window = window.map_or(0, |window| window.0 as isize);
    let text = ask.ok_or_cancel();
    Some(crate::quitting::asks(window, &ask.title, &text))
}

/// Brings the main window, and the question over it if one is open, to the front: from behind
/// other apps and the app's own approval windows, hidden or minimised.
fn bring_forward(app: &AppHandle) {
    approvals_on_top(app, false);
    let front = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(main) = front.get_webview_window(MAIN_WINDOW) else {
            return;
        };
        #[cfg(target_os = "macos")]
        if let Ok(window) = main.ns_window() {
            crate::quitting::forward(window);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = main.unminimize();
            let _ = main.show();
            let _ = main.set_focus();
        }
        #[cfg(target_os = "linux")]
        crate::quitting::forward();
        #[cfg(windows)]
        if let Ok(window) = main.hwnd() {
            crate::quitting::forward(window.0 as isize);
        }
    });
}

/// Whether the approval windows stay in front of everything, as they are made to.
fn approvals_on_top(app: &AppHandle, on_top: bool) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(bridge::APPROVAL_PREFIX) {
            let _ = window.set_always_on_top(on_top);
        }
    }
}

/// Leaves the open Workspace by `way`, and does `then` unless the person stays: on a thread of
/// its own, since the page and the person take their time.
fn leave(app: &AppHandle, way: Way, then: impl FnOnce(&AppHandle, Attempt) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(attempt) = may_leave(&app, way) {
            then(&app, attempt);
        }
    });
}

/// Closes the main window. Its page goes first, then its Workspace's server stops; both while
/// the window is still there, so that no other Workspace can have been opened by then.
fn let_go(app: &AppHandle, attempt: Attempt) {
    let Some(main) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let _ = main.eval(leaving::GO_SCRIPT);
    let empty = Url::parse(EMPTY_PAGE).expect("a URL");
    if main.navigate(empty).is_ok() {
        attempt.until_gone(leaving::GONE);
    }
    let state = app.state::<AppState>();
    *state.open.lock().unwrap() = None;
    state.begin_stop();
    let _ = main.destroy();
    // `open_workspace` waits for as long as the attempt is on.
    let until = Instant::now() + leaving::GONE;
    while app.get_webview_window(MAIN_WINDOW).is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// "Switch Workspace…", once the Workspace may be left: shows the start screen, stops what is
/// running, closes the main window.
fn switch(app: &AppHandle, attempt: Attempt) {
    if open_setup(app, None).is_err() {
        return;
    }
    let state = app.state::<AppState>();
    state.run.cancel();
    state.sender.stop(None);
    runner(app).cancel_all();
    let_go(app, attempt);
}

/// Quits, once the open Workspace may be left. At once when none is open.
fn quit(app: &AppHandle) {
    leave(app, Way::Quit, |app, attempt| {
        app.exit(0);
        // The app is ending: nothing asks any more.
        std::mem::forget(attempt);
    });
}

/// macOS asks whether the app may end, for the Dock's "Quit" and others that do not come
/// through the menu. With a Workspace open the answer is "not now", and the app quits as from
/// the menu.
#[cfg(target_os = "macos")]
fn ends_at_once(app: &AppHandle) -> bool {
    let open = app.get_webview_window(MAIN_WINDOW).is_some();
    if open {
        quit(app);
    }
    !open
}

// ---- opening a Workspace -----------------------------------------------------------------

/// Opens a Workspace in the main window and closes the start screen. The error is a
/// sentence for the start screen.
async fn open_workspace(app: &AppHandle, entry: Entry) -> Result<(), String> {
    let state = app.state::<AppState>();
    let _opening = state
        .opening
        .try_lock()
        .map_err(|_| "Another workspace is being opened.".to_owned())?;
    // One Workspace at a time. The one that was just left may take a moment to go, when its
    // page hangs.
    let until = Instant::now() + 3 * leaving::GONE;
    while app.get_webview_window(MAIN_WINDOW).is_some() {
        if !state.leaving.is_on() || Instant::now() >= until {
            return Err("Close the open workspace first.".to_owned());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    state.stopped().await;
    // As it is now: it may have been moved, or sent to a Team server, since it was listed.
    let entry = workspaces(app)
        .registry
        .lock()
        .unwrap()
        .to_open(&entry.id)?;

    let granted = state.granted.lock().unwrap().clone();
    match entry.kind {
        Kind::Team => {
            let origin = entry
                .address
                .clone()
                .ok_or("That workspace has no address.")?;
            let checked = origin.clone();
            let health =
                tauri::async_runtime::spawn_blocking(move || address::check_health(&checked))
                    .await
                    .ok()
                    .and_then(Result::ok);
            let Some(health) = health else {
                return Err(format!(
                    "“{}” did not answer; check that its server is running and try again.",
                    entry.name
                ));
            };
            // A server older than this app: refused if this app no longer works with it,
            // otherwise opened, and said once (desktop.md, "An outdated Team server").
            let version = app.package_info().version.clone();
            let oldest = server_version::OLDEST_SERVER.and_then(server_version::parse);
            let standing =
                server_version::standing(&version, oldest.as_ref(), health.version.as_ref());
            if standing == Standing::TooOld {
                return Err(server_version::too_old(
                    &entry.name,
                    health.version.as_ref(),
                    &version,
                ));
            }
            if granted.is_some_and(|g| g != origin) {
                return restart_into(app, &entry);
            }
            open_main(app, &entry, &origin, &origin)
                .map_err(|_| "The window could not be opened.".to_owned())?;
            if standing == Standing::Outdated {
                let key = server_version::said_key(health.version.as_ref(), &version);
                let first = workspaces(app)
                    .registry
                    .lock()
                    .unwrap()
                    .say_outdated_once(&entry.id, &key);
                if first {
                    let (title, text) =
                        server_version::outdated(&entry.name, health.version.as_ref(), &version);
                    say(app, title, text, rfd::MessageButtons::Ok, |_| {});
                }
            }
        }
        Kind::Local => {
            // The embedded server's port is new at every start, so its origin is never the
            // one already granted.
            if granted.is_some() {
                return restart_into(app, &entry);
            }
            let server = start_embedded(app, &entry).await?;
            let opened = address::embedded_origin(server.origin()).and_then(|origin| {
                open_main(app, &entry, &origin, server.entry_url())
                    .map_err(|_| "The window could not be opened.".to_owned())
            });
            if let Err(message) = opened {
                server.stop().await;
                return Err(message);
            }
            state.embedded.lock().unwrap().server = Some(server);
            back_up(app, &entry.id);
        }
    }

    let _ = workspaces(app)
        .registry
        .lock()
        .unwrap()
        .opened(&entry.id, now_ms() as i64);
    if let Some(setup) = app.get_webview_window(SETUP_WINDOW) {
        let _ = setup.close();
    }
    Ok(())
}

/// The bridge was granted to another origin in this run of the app, and a grant cannot be
/// taken back: start again, so that only the new origin has it, and open `entry` then.
fn restart_into(app: &AppHandle, entry: &Entry) -> Result<(), String> {
    workspaces(app)
        .registry
        .lock()
        .unwrap()
        .set_open_next(&entry.id)?;
    app.request_restart();
    Ok(())
}

/// Starts the embedded server for a Local Workspace, on the app's own async runtime.
async fn start_embedded(app: &AppHandle, entry: &Entry) -> Result<LocalServer, String> {
    const NOT_STARTED: &str = "The workspace could not be opened on this computer.";
    let ws = workspaces(app);
    let web_dir = match ws.web_dir.get() {
        Some(dir) => dir.clone(),
        None => {
            let root = ws.data_dir.clone();
            let dir = tauri::async_runtime::spawn_blocking(move || webui::unpack(&root))
                .await
                .map_err(|_| NOT_STARTED.to_owned())?
                .map_err(|_| NOT_STARTED.to_owned())?;
            ws.web_dir.get_or_init(|| dir).clone()
        }
    };
    let (db, port) = {
        let registry = ws.registry.lock().unwrap();
        // Without a remembered port (the list could not be saved) the OS chooses one; the
        // Workspace opens all the same, only its address is new.
        (
            registry.db_path(&entry.id),
            registry.port_for(&entry.id).ok().flatten(),
        )
    };
    let options = local_options(entry, db, web_dir, port);
    // The start screen gets a sentence; what the server said is not ours to word. Debug
    // builds print it for whoever is working on the app (it names files, never the key).
    start_local(options).await.map_err(|_error| {
        #[cfg(debug_assertions)]
        eprintln!("The Local Workspace did not start: {_error}");
        NOT_STARTED.to_owned()
    })
}

/// How a Local Workspace's server is started. The one place that says whether it is
/// read-only (a Workspace moved to a Team server, docs/specs/team-move.md, Contract A).
fn local_options(entry: &Entry, db: PathBuf, web_dir: PathBuf, port: Option<u16>) -> LocalOptions {
    let preset = entry
        .preset
        .as_deref()
        .and_then(Preset::from_id)
        .unwrap_or(Preset::Blank);
    let read_only = entry.read_only();
    let moved_to = if read_only {
        entry.moved_to.clone()
    } else {
        None
    };
    LocalOptions {
        db,
        web_dir,
        preset,
        member_name: workspaces::member_name(),
        // When it is taken the server listens on another port for this once; the
        // remembered one is kept for the next start.
        port,
        read_only,
        moved_to,
    }
}

const NOT_COPIED: &str = "The workspace could not be copied for the move.";

/// Contract A's `export_for_move` (docs/specs/team-move.md): a Workspace file to hand to a
/// Team server, written whole or not at all; a failure is a sentence.
fn export_for_move(db: &Path, dest: &Path) -> Result<(), String> {
    portable::write_replacing(
        dest,
        |tmp| {
            infall_server::local::export_for_move(db, tmp).map_err(|e| port_sentence(e, NOT_COPIED))
        },
        NOT_COPIED,
    )
}

// ---- backups (docs/specs/portability.md, decision 2) --------------------------------------

/// Makes a backup of a Local Workspace that has just been opened, if one is due, on a
/// thread of its own: the Workspace is already open and never waits for it. A failure is
/// written to the log and tried again at the next opening.
fn back_up(app: &AppHandle, id: &str) {
    let (db, dir) = {
        let ws = workspaces(app);
        let registry = ws.registry.lock().unwrap();
        (registry.db_path(id), registry.backups_dir(id))
    };
    let state = app.state::<AppState>();
    let mut backups = state.backups.lock().unwrap();
    backups.retain(|_, task| !task.inner().is_finished());
    if backups.contains_key(id) {
        return;
    }
    let done = app.clone();
    let workspace = id.to_owned();
    let task = tauri::async_runtime::spawn_blocking(move || {
        let made = portable::keep_backed_up(&db, &dir, now_ms() as i64, |db, dest| {
            export_workspace(db, dest).map_err(|e| e.to_string())
        });
        match made {
            Ok(newest) => {
                let _ = workspaces(&done)
                    .registry
                    .lock()
                    .unwrap()
                    .set_last_backup(&workspace, newest);
            }
            Err(e) => eprintln!("Infall: no backup of a workspace was made this time: {e}"),
        }
    });
    backups.insert(id.to_owned(), task);
}

/// Waits for the backup of `id` being made, if one is.
async fn backup_done(state: &AppState, id: &str) {
    let task = state.backups.lock().unwrap().remove(id);
    if let Some(task) = task {
        let _ = task.await;
    }
}

// ---- the system's file dialogs -----------------------------------------------------------

const NO_DIALOG: &str = "The file dialog could not be shown.";

/// Held while a dialog shows: one at a time, for every window.
struct DialogSlot<'a>(&'a AtomicBool);

impl<'a> DialogSlot<'a> {
    fn take(state: &'a AppState) -> Result<DialogSlot<'a>, String> {
        state
            .dialog
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| DialogSlot(&state.dialog))
            .map_err(|_| "A file dialog is already open.".to_owned())
    }
}

impl Drop for DialogSlot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Shows a dialog `make` builds (on the main thread, as the systems want), attached to the
/// window it was asked from, and returns the path chosen: `None` when the person cancelled.
async fn ask_path<F, D>(app: &AppHandle, make: F) -> Result<Option<PathBuf>, String>
where
    F: FnOnce() -> D + Send + 'static,
    D: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
{
    let (chosen, answer) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let dialog = make();
        // The answer is waited for away from the main thread, which keeps the dialog going.
        std::thread::spawn(move || {
            let _ = chosen.send(tauri::async_runtime::block_on(dialog));
        });
    })
    .map_err(|_| NO_DIALOG.to_owned())?;
    tauri::async_runtime::spawn_blocking(move || {
        answer
            .recv()
            .ok()
            .flatten()
            .map(|file| file.path().to_path_buf())
    })
    .await
    .map_err(|_| NO_DIALOG.to_owned())
}

/// A save dialog suggesting `name`, offering `filter` (a label and an extension) if given.
async fn ask_save_path(
    app: &AppHandle,
    parent: tauri::Window,
    name: String,
    filter: Option<(&'static str, &'static str)>,
) -> Result<Option<PathBuf>, String> {
    ask_path(app, move || {
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_parent(&parent)
            .set_file_name(name)
            .set_can_create_directories(true);
        if let Some((label, extension)) = filter {
            dialog = dialog.add_filter(label, &[extension]);
        }
        dialog.save_file()
    })
    .await
}

/// A sentence for the start screen from what the server crate said. Its sentences are fit
/// to show as they are (Contract A), except the system's own words about files.
fn port_sentence(error: PortError, io: &str) -> String {
    match error {
        PortError::Io(_) => io.to_owned(),
        other => other.to_string(),
    }
}

// ---- commands of the start screen (docs/specs/local.md, Contract C) ----------------------

fn check_setup_caller(webview: &Webview) -> Result<(), String> {
    bridge::check_setup_caller(webview.label(), webview.url().ok().as_ref())
}

#[derive(serde::Serialize)]
struct StartView {
    workspaces: Vec<workspaces::Listed>,
    notice: Option<String>,
}

/// Every Workspace, newest first, and why the app came back here, if it did (said once).
#[tauri::command]
fn start_view(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<StartView, String> {
    check_setup_caller(&webview)?;
    let registry = workspaces(&app);
    let registry = registry.registry.lock().unwrap();
    registry.prune_moves(now_ms() as i64);
    let listed = registry
        .list()?
        .iter()
        .map(|entry| {
            let mut listed = entry.listed();
            if entry.kind == Kind::Local {
                listed.files = stored_files(&registry.db_path(&entry.id));
                let pending = registry.move_of(&entry.id)?;
                listed.move_sent = pending.as_ref().is_some_and(|m| m.sent);
                listed.move_waiting = pending.map(|m| m.origin);
            }
            Ok(listed)
        })
        .collect::<Result<_, String>>()?;
    Ok(StartView {
        workspaces: listed,
        notice: match (state.notice.lock().unwrap().take(), registry.take_notice()) {
            (Some(first), Some(damaged)) => Some(format!("{first} {damaged}")),
            (first, damaged) => first.or(damaged),
        },
    })
}

/// How many PDFs a Local Workspace keeps with its database, and their size (`WorkspaceEntry
/// .files`): when it has some, Export… asks whether to include them.
fn stored_files(db: &Path) -> Option<FilesSummary> {
    let stats = infall_server::local::file_stats(db).ok()?;
    Some(FilesSummary {
        count: stats.count,
        bytes: stats.bytes,
    })
}

/// Writes a Workspace file of the database at `db` to `dest`, with the Workspace's PDFs or
/// without them (docs/specs/pdf-sources.md, decision 6; Export… asks, backups always include
/// them).
fn export_with_files(db: &Path, dest: &Path, include_files: bool) -> Result<(), PortError> {
    infall_server::local::export_workspace_with(
        db,
        dest,
        infall_server::local::ExportOptions { include_files },
    )
}

/// Makes a Local Workspace from a Preset and opens it.
#[tauri::command]
async fn workspace_create(
    webview: Webview,
    app: AppHandle,
    preset: String,
    name: Option<String>,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    if Preset::from_id(&preset).is_none() {
        return Err("There is no such kind of workspace.".to_owned());
    }
    let entry = workspaces(&app)
        .registry
        .lock()
        .unwrap()
        .create_local(&preset, name.as_deref())?;
    let id = entry.id.clone();
    let opened = open_workspace(&app, entry).await;
    if opened.is_err() {
        // Nothing the Member made is lost: what failed to open was made just now.
        let _ = workspaces(&app).registry.lock().unwrap().remove(&id);
    }
    opened
}

/// Checks the address, asks the server for its health, remembers the Team Workspace and
/// opens it.
#[tauri::command]
async fn workspace_connect(
    webview: Webview,
    app: AppHandle,
    address: String,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    let origin = address::parse_server_address(&address)?;
    let checked = origin.clone();
    tauri::async_runtime::spawn_blocking(move || address::check_health(&checked))
        .await
        .map_err(|_| "The address could not be checked. Try again.".to_owned())??;
    let entry = workspaces(&app)
        .registry
        .lock()
        .unwrap()
        .remember_team(&origin)?;
    open_workspace(&app, entry).await
}

#[tauri::command]
async fn workspace_open(webview: Webview, app: AppHandle, id: String) -> Result<(), String> {
    check_setup_caller(&webview)?;
    let entry = workspaces(&app).registry.lock().unwrap().get(&id)?;
    open_workspace(&app, entry).await
}

#[tauri::command]
fn workspace_rename(
    webview: Webview,
    app: AppHandle,
    id: String,
    name: String,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    workspaces(&app).registry.lock().unwrap().rename(&id, &name)
}

/// A Local Workspace's files are deleted for good; a Team Workspace is only forgotten.
/// Never the open one.
#[tauri::command]
async fn workspace_remove(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    // Not while it is being opened, nor while its server is still stopping.
    let _opening = state
        .opening
        .try_lock()
        .map_err(|_| "A workspace is being opened; try again in a moment.".to_owned())?;
    if state.open_id().as_deref() == Some(id.as_str()) {
        return Err("This workspace is open; switch to another one before removing it.".to_owned());
    }
    state.stopped().await;
    // Its backup, if one is being made, is finished first: then everything goes.
    backup_done(&state, &id).await;
    let registry = &workspaces(&app).registry;
    moving::forget(registry, &state.sender, &id)?;
    let registry = registry.lock().unwrap();
    let entry = registry.get(&id)?;
    registry.remove(&id)?;
    drop(registry);
    // A Local Workspace is gone for good, and so are the Runs approved in it. A Team
    // Workspace's approvals stay: its server is still there, and may be signed in to again.
    if entry.kind == Kind::Local {
        let _ = runner(&app).forget_approvals_for(&entry.approvals_key());
    }
    Ok(())
}

/// The Local Workspace `id`, or the sentence for why it is not one.
fn local_entry(app: &AppHandle, id: &str) -> Result<Entry, String> {
    let entry = workspaces(app).registry.lock().unwrap().get(id)?;
    if entry.kind != Kind::Local {
        return Err("Only a workspace on this computer has a Workspace file.".to_owned());
    }
    Ok(entry)
}

/// Writes a Workspace file of a Local Workspace where the Member chooses (open or not: the
/// copy is consistent either way). The path written, or `None` when they cancelled.
/// `include_files` (`includeFiles` on the page): whether its PDFs go in; absent, they do.
#[tauri::command]
async fn workspace_export(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    include_files: Option<bool>,
) -> Result<Option<String>, String> {
    let include_files = include_files.unwrap_or(true);
    check_setup_caller(&webview)?;
    let entry = local_entry(&app, &id)?;
    let db = workspaces(&app).registry.lock().unwrap().db_path(&id);
    if !db.is_file() {
        return Err("This workspace has nothing in it to export yet.".to_owned());
    }
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let name = format!(
            "{}.{WORKSPACE_EXTENSION}",
            portable::safe_stem(&entry.name, "Workspace")
        );
        let filter = Some(("Workspace file", WORKSPACE_EXTENSION));
        ask_save_path(&app, webview.window(), name, filter).await?
    };
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let dest = portable::with_extension(chosen, WORKSPACE_EXTENSION);
    const NOT_WRITTEN: &str = "The Workspace file could not be written there.";
    let written = dest.clone();
    tauri::async_runtime::spawn_blocking(move || {
        portable::write_replacing(
            &written,
            |tmp| {
                export_with_files(&db, tmp, include_files)
                    .map_err(|e| port_sentence(e, NOT_WRITTEN))
            },
            NOT_WRITTEN,
        )
    })
    .await
    .map_err(|_| NOT_WRITTEN.to_owned())??;
    Ok(Some(dest.display().to_string()))
}

/// Makes a new Local Workspace from a Workspace file the Member chooses — or from a Local
/// Workspace's own database (`.sqlite`) copied out of the app's data folder by hand — and
/// opens it. Nothing happens when they cancel.
#[tauri::command]
async fn workspace_import(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let parent = webview.window();
        ask_path(&app, move || {
            rfd::AsyncFileDialog::new()
                .set_parent(&parent)
                .add_filter(
                    "Workspace file or database",
                    &[WORKSPACE_EXTENSION, portable::DATABASE_EXTENSION],
                )
                .pick_file()
        })
        .await?
    };
    let Some(file) = chosen else {
        return Ok(());
    };
    const NOT_READ: &str = "That file could not be read.";
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let importing = app.clone();
    let entry = tauri::async_runtime::spawn_blocking(move || {
        workspaces(&importing)
            .registry
            .lock()
            .unwrap()
            .import_local(&stem, |db: &Path| {
                import_workspace(&file, db)
                    .map(|imported| imported.preset.map(|p| p.id().to_owned()))
                    .map_err(|e| port_sentence(e, NOT_READ))
            })
    })
    .await
    .map_err(|_| NOT_READ.to_owned())??;
    // Should it not open now, it is kept all the same: it is in the list, to open later.
    open_workspace(&app, entry).await
}

/// Shows a Local Workspace's folder (its database, and its backups) in the file manager.
#[tauri::command]
fn workspace_reveal(webview: Webview, app: AppHandle, id: String) -> Result<(), String> {
    check_setup_caller(&webview)?;
    local_entry(&app, &id)?;
    let dir = workspaces(&app).registry.lock().unwrap().local_dir(&id);
    if !dir.is_dir() {
        return Err("This workspace's folder is no longer on this computer.".to_owned());
    }
    tauri_plugin_opener::open_path(&dir, None::<&str>)
        .map_err(|_| "The folder could not be shown.".to_owned())
}

/// Moves a Local Workspace onto a Team server (docs/specs/team-move.md, decision 4 and
/// Contract C): checks the address as `workspace_connect` does, writes a Workspace file of
/// it into the app's own private folder, remembers the pending move, remembers the Team
/// Workspace and opens it. The server's page then has the file sent, or takes it, through the
/// bridge (`moveHandover`, `sendMove` or `moveFile`, `moveDone`); until it says the server has
/// it, nothing about the Local Workspace changes.
#[tauri::command]
async fn workspace_move(
    webview: Webview,
    app: AppHandle,
    id: String,
    address: String,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    let entry = workspaces(&app).registry.lock().unwrap().get(&id)?;
    if entry.kind != Kind::Local {
        return Err("Only a workspace on this computer can be moved to a Team server.".to_owned());
    }
    if let Some(to) = &entry.moved_to {
        return Err(format!(
            "This workspace was already moved to {}; open it there.",
            to.split_once("://").map_or(to.as_str(), |(_, host)| host)
        ));
    }
    let db = workspaces(&app).registry.lock().unwrap().db_path(&id);
    if !db.is_file() {
        return Err("This workspace has nothing in it to move yet.".to_owned());
    }
    let origin = address::parse_server_address(&address)?;
    workspaces(&app)
        .registry
        .lock()
        .unwrap()
        .not_sent(&id, Some(&origin))?;
    let checked = origin.clone();
    let health = tauri::async_runtime::spawn_blocking(move || address::check_health(&checked))
        .await
        .map_err(|_| "The address could not be checked. Try again.".to_owned())??;

    // The Team Workspace is remembered first: a move is kept only towards one that is.
    let team = workspaces(&app)
        .registry
        .lock()
        .unwrap()
        .remember_team(&origin)?;
    let made = {
        let (app, id) = (app.clone(), id.clone());
        let host = workspaces::host_name(&origin);
        tauri::async_runtime::spawn_blocking(move || {
            let takes = |bytes| server_version::takes(bytes, &host, health.version.as_ref());
            moving::make(&workspaces(&app).registry, &id, takes, export_for_move)
        })
        .await
        .map_err(|_| NOT_COPIED.to_owned())??
    };
    let ws = workspaces(&app);
    let kept = {
        let registry = ws.registry.lock().unwrap();
        let kept = registry.add_pending_move(&id, &origin, &made.file, now_ms() as i64, made.state);
        if kept.is_err() {
            let _ = std::fs::remove_file(registry.moves_dir().join(&made.file));
        }
        kept
    };
    kept?;
    // Should it not open now, the move stays pending (a week): signing in to that server
    // later picks it up.
    open_workspace(&app, team).await
}

/// Contract C's `workspace_move_cancel`: the move of a Local Workspace that is waiting for a
/// Team server is forgotten with its file, and the Workspace stays as it is.
#[tauri::command]
fn workspace_move_cancel(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    moving::cancel(&workspaces(&app).registry, &state.sender, &id)
}

// ---- commands behind `window.infallDesktop` ----------------------------------------------

fn check_bridge_caller(webview: &Webview, state: &AppState, key: &str) -> Result<String, String> {
    let origin = state.granted.lock().unwrap().clone();
    let page = webview.url().ok();
    bridge::check_caller(
        webview.window().label(),
        page.as_ref(),
        origin.as_deref(),
        key,
        &state.bridge_key,
    )?;
    origin.ok_or_else(|| "Not allowed.".to_owned())
}

/// Back to the start screen, as the menu item "Switch Workspace…" does.
#[tauri::command]
async fn switch_workspace(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    // Waited for elsewhere: the page that asked has to answer meanwhile.
    leave(&app, Way::Switch, switch);
    Ok(())
}

/// The page's answer when it was asked before the Workspace is left (`may_leave`), through the
/// bridge script: whether something typed would be lost, `null` from a page that cannot say.
#[tauri::command]
fn leaving_said(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    ticket: u64,
    lost: Option<bool>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    state.leaving.said(ticket, lost);
    Ok(())
}

/// Saves text where the Member chooses, in the system's save dialog (Contract D): `true`
/// once written whole, `false` when they cancelled.
#[tauri::command]
async fn save_file(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    suggested_name: String,
    text: String,
) -> Result<bool, String> {
    check_bridge_caller(&webview, &state, &key)?;
    if text.len() > MAX_SAVE_BYTES {
        return Err("The file is too large to save (at most 20 MB).".to_owned());
    }
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let name = portable::safe_file_name(&suggested_name, "Untitled");
        ask_save_path(&app, webview.window(), name, None).await?
    };
    let Some(dest) = chosen else {
        return Ok(false);
    };
    const NOT_WRITTEN: &str = "The file could not be written there.";
    tauri::async_runtime::spawn_blocking(move || {
        portable::write_replacing(
            &dest,
            |tmp| std::fs::write(tmp, text.as_bytes()).map_err(|_| NOT_WRITTEN.to_owned()),
            NOT_WRITTEN,
        )
    })
    .await
    .map_err(|_| NOT_WRITTEN.to_owned())??;
    Ok(true)
}

/// Opens the system's print dialog for the page (what `window.print()` does on macOS;
/// see `bridge::OWN_PRINT`).
#[tauri::command]
async fn print_page(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    webview
        .print()
        .map_err(|_| "The page could not be printed.".to_owned())
}

/// What the page's Undo and Redo would do now (`window.__infallUndo.state()`, sent by the
/// bridge script), for the Edit menu's two items. The page gets nothing back.
#[tauri::command]
fn undo_state(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    undo: Option<String>,
    redo: Option<String>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    EditMenu::page_said(&app, UndoSteps::from_page(undo.as_deref(), redo.as_deref()));
    Ok(())
}

/// Tells the main window's page through `on_change` whether the window is fullscreen: now,
/// and again whenever that changes (`tell_fullscreen`). The page can only read this; the
/// latest call's channel replaces the one before.
#[tauri::command]
fn window_fullscreen(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    on_change: Channel<bool>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    // Held while the state is read and sent, so that a change cannot come in between.
    let mut watch = state.fullscreen.lock().unwrap();
    let on = webview.window().is_fullscreen().unwrap_or(false);
    // Every value goes through the channel, the first one too: its messages are numbered,
    // so the page never takes an older one for the latest.
    let _ = on_change.send(on);
    *watch = Some(FullscreenWatch {
        channel: on_change,
        said: on,
    });
    Ok(())
}

/// The page's interface scale (`infallDesktop.chromeScale`), which the traffic lights follow
/// (macOS; see `open_main`). Checked and clamped to the setting's range (`bridge::chrome_scale`):
/// all a page can do with it is move the lights up or down within that. Remembered for this
/// Workspace's next main window. Elsewhere nothing happens. Async: it runs off the main
/// thread, so that waking the event loop below reaches the runtime plugin as a message.
#[tauri::command]
async fn chrome_scale(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    scale: f64,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    let scale = bridge::chrome_scale(scale)?;
    #[cfg(target_os = "macos")]
    {
        state.lights.set(bridge::traffic_light_y(scale));
        let _ = app.run_on_main_thread(|| {});
        if let (Some(id), Ok(config)) = (state.open_id(), app.path().app_config_dir()) {
            let _ =
                tauri::async_runtime::spawn_blocking(move || chrome::remember(&config, &id, scale))
                    .await;
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, scale);
    Ok(())
}

/// The main window may have entered or left fullscreen: its page is told, if the state is
/// not what it was last told.
fn tell_fullscreen(app: &AppHandle) {
    let Some(main) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let state = app.state::<AppState>();
    let mut watch = state.fullscreen.lock().unwrap();
    let Some(watch) = watch.as_mut() else {
        return;
    };
    let Ok(on) = main.is_fullscreen() else {
        return;
    };
    if on != watch.said {
        watch.said = on;
        let _ = watch.channel.send(on);
    }
}

// ---- moving a Local Workspace onto this server (docs/specs/team-move.md, Contract C) ----
//
// Each of these answers only the main window's page, on the open Workspace's origin, with
// the key (`check_bridge_caller`), and only about a move pending to that origin: a page of
// any other server learns nothing and gets nothing.

/// The pending move's Workspace name and file size, or `None` when nothing is being moved
/// to this server.
#[tauri::command]
async fn move_handover(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<Option<workspaces::Handover>, String> {
    let origin = check_bridge_caller(&webview, &state, &key)?;
    tauri::async_runtime::spawn_blocking(move || {
        let registry = &workspaces(&app).registry;
        moving::hand_over(registry, &origin, now_ms() as i64, export_for_move)
    })
    .await
    .map_err(|_| NOT_COPIED.to_owned())?
}

/// A piece of the pending move's Workspace file (see `transfer`): the bridge script calls
/// it until it has the whole file.
#[tauri::command]
async fn move_file_chunk(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    offset: u64,
) -> Result<transfer::Chunk, String> {
    let origin = check_bridge_caller(&webview, &state, &key)?;
    tauri::async_runtime::spawn_blocking(move || {
        let registry = &workspaces(&app).registry;
        let (now, first) = (now_ms() as i64, offset == 0);
        let path = moving::give(registry, &origin, now, first, export_for_move)?
            .ok_or(NOTHING_TO_HAND_OVER)?;
        transfer::read_chunk(&path, offset)
    })
    .await
    .map_err(|_| "The Workspace file could not be read. Try again.".to_owned())?
}

/// Sends the pending move's Workspace file to this server from disk, with the import ticket the
/// page got from it, and answers with what the server said (`sending`). `id` is the page's
/// name for it, for `move_send_stop`. The file goes to the origin of the page that asked, and
/// nowhere else.
#[tauri::command]
async fn move_send(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    id: String,
    ticket: String,
    on_progress: Channel<(u64, u64)>,
) -> Result<Answer, NoAnswer> {
    let origin = check_bridge_caller(&webview, &state, &key).map_err(NoAnswer::not_sent)?;
    let ticket = sending::ticket(ticket)?;
    // From here on it can be stopped, also while the file is made again.
    let sending = Sending::new(id);
    let slot = state.sender.begin(&origin, &sending)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let registry = workspaces(&app).registry.clone();
        let errand = Errand {
            origin,
            ticket,
            progress: Box::new(move |sent, of| {
                let _ = on_progress.send((sent, of));
            }),
        };
        let now = now_ms() as i64;
        let limits = &sending::LIMITS;
        let sent = moving::send(&registry, &sending, errand, limits, now, export_for_move);
        // The page may be gone, and the start screen in its place.
        if let Some(setup) = app.get_webview_window(SETUP_WINDOW) {
            let _ = setup.eval("window.dispatchEvent(new Event('infall-moves'))");
        }
        sent
    })
    .await
    .unwrap_or_else(|_| Err(NoAnswer::not_known()))
}

/// Stops the sending `id`, unless the whole file has gone. Whether it was in time.
#[tauri::command]
async fn move_send_stop(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    id: String,
) -> Result<bool, String> {
    check_bridge_caller(&webview, &state, &key)?;
    Ok(state.sender.stop(Some(&id)))
}

/// The page says whether this server took the Workspace. `ok`: the Local Workspace is marked
/// as moved here (it opens read-only from now on) and its file is deleted (`cancel` is not
/// looked at). Not `ok`: the move stays, so the Admin can try again; with `cancel` (the server
/// can never take it) the move is forgotten with its file and the Local Workspace stays as it
/// was.
#[tauri::command]
fn move_done(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    ok: bool,
    cancel: Option<bool>,
) -> Result<(), String> {
    let origin = check_bridge_caller(&webview, &state, &key)?;
    let registry = &workspaces(&app).registry;
    let (cancel, now) = (cancel == Some(true), now_ms() as i64);
    match moving::done(registry, &state.sender, &origin, ok, cancel, now)? {
        true => Ok(()),
        false => Err(NOTHING_TO_HAND_OVER.to_owned()),
    }
}

// ---- saving a file the page made (docs/specs/desktop.md, M18) ---------------------------
//
// `saveBinaryFile`: the bytes come first, in pieces (see `transfer`), then the save dialog,
// as for `saveFile`. One file at a time; a new one, or the page going away, drops the last.

/// Starts receiving a file of `size` bytes; the ticket names it in the next calls.
#[tauri::command]
fn save_binary_begin(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    size: u64,
) -> Result<String, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let upload = Upload::begin(size)?;
    let ticket = upload.ticket().to_owned();
    *state.upload.lock().unwrap() = Some(upload);
    Ok(ticket)
}

/// The next piece of the file, as base64, starting at `offset`.
#[tauri::command]
fn save_binary_chunk(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    ticket: String,
    offset: u64,
    data: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    let mut slot = state.upload.lock().unwrap();
    let pushed = match slot.as_mut() {
        Some(upload) => upload.push(&ticket, offset, &data),
        None => Err("The file could not be saved. Try again.".to_owned()),
    };
    if pushed.is_err() {
        // Half a file is never saved: the page starts again.
        *slot = None;
    }
    pushed
}

/// All of it has come: the system's save dialog, suggesting `suggested_name` (made safe as
/// for `saveFile`), then the file is written whole. `false` when the Member cancelled.
#[tauri::command]
async fn save_binary_finish(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    ticket: String,
    suggested_name: String,
) -> Result<bool, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let upload = state.upload.lock().unwrap().take();
    let bytes = upload
        .ok_or_else(|| "The file could not be saved. Try again.".to_owned())?
        .finish(&ticket)?;
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let name = portable::safe_file_name(&suggested_name, "Untitled");
        ask_save_path(&app, webview.window(), name, None).await?
    };
    let Some(dest) = chosen else {
        return Ok(false);
    };
    const NOT_WRITTEN: &str = "The file could not be written there.";
    tauri::async_runtime::spawn_blocking(move || {
        portable::write_replacing(
            &dest,
            |tmp| std::fs::write(tmp, &bytes).map_err(|_| NOT_WRITTEN.to_owned()),
            NOT_WRITTEN,
        )
    })
    .await
    .map_err(|_| NOT_WRITTEN.to_owned())??;
    Ok(true)
}

// ---- PDFs (docs/specs/pdf-sources.md, decision 10 and "Desktop"; desktop.md, M19) --------
//
// `pickFolder`: the system's folder dialog; the page gets a token and the folder's name, never
// its path. `readFileIn`: a PDF inside that folder, in pieces (see `files`, `transfer`).
// `openExternally`: a PDF the page hands over (its bytes sent as for `saveBinaryFile`), written
// to a private temporary file and opened in the system's viewer.

/// The system's folder dialog. `None` when the Member cancelled.
#[tauri::command]
async fn pick_folder(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<Option<files::Picked>, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let parent = webview.window();
        ask_path(&app, move || {
            rfd::AsyncFileDialog::new()
                .set_parent(&parent)
                .set_title("Choose the folder with the PDFs")
                .pick_folder()
        })
        .await?
    };
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    // Still the page that asked: one that came after it must not get its folder.
    check_bridge_caller(&webview, &state, &key)?;
    state.folders.lock().unwrap().pick(&chosen).map(Some)
}

/// A piece of the PDF `path` names inside the folder of `token` (see `files::resolve_in`).
#[tauri::command]
async fn folder_file_chunk(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    token: String,
    path: String,
    offset: u64,
) -> Result<transfer::Chunk, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let folder = state
        .folders
        .lock()
        .unwrap()
        .get(&token)
        .map(Path::to_path_buf)
        .ok_or("Choose the folder again.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let file = files::resolve_in(&folder, &path)?;
        files::read_pdf_chunk(&file, offset)
    })
    .await
    .map_err(|_| "The file could not be read. Try again.".to_owned())?
}

/// The PDF the page sent (`save_binary_begin` and `save_binary_chunk` first) is written to a
/// private temporary file and opened in the system's viewer. At most one every second.
#[tauri::command]
async fn open_external_finish(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    ticket: String,
    suggested_name: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    let upload = state.upload.lock().unwrap().take();
    let bytes = upload
        .ok_or_else(|| "The PDF could not be opened. Try again.".to_owned())?
        .finish(&ticket)?;
    files::check_for_viewer(&bytes)?;
    let now = now_ms();
    let last = state.last_viewer.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 1000
        || state
            .last_viewer
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return Err("A PDF is being opened already. Try again in a moment.".to_owned());
    }
    let cache = workspaces(&app).cache_dir.clone();
    let path = tauri::async_runtime::spawn_blocking(move || {
        files::write_for_viewer(&cache, &suggested_name, &bytes)
    })
    .await
    .map_err(|_| "The PDF could not be opened on this computer.".to_owned())??;
    // Handed to the operating system as one argument; no shell is involved. The file ends in
    // `.pdf` and starts as a PDF does, so it opens in whatever views PDFs here.
    tauri_plugin_opener::open_path(&path, None::<&str>)
        .map_err(|_| "No program on this computer opened the PDF.".to_owned())
}

// ---- files and a folder for the AI sidebar (docs/specs/desktop.md, M21) -----------------
//
// `addFile`: the bytes come in pieces as for `saveBinaryFile` (see `transfer`), then are
// written into the Conversation's own folder (see `infall_claude_driver::conversation`).
// `openFolder`: the system's folder dialog; the page is told the folder's name only.

const NOT_ADDED: &str = "The file could not be added. Try again.";

/// Starts receiving a file of `size` bytes named `name` for `conversation`, if it fits the
/// Conversation's limits; the ticket names it in the next calls.
#[tauri::command]
fn ai_file_begin(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    conversation: String,
    name: String,
    size: u64,
) -> Result<String, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let page = {
        let conversations = state.conversations.lock().unwrap();
        conversations.check_room(&conversation, size)?;
        conversations.page()
    };
    let upload = Upload::begin(size)?;
    let ticket = upload.ticket().to_owned();
    *state.ai_upload.lock().unwrap() = Some(AiUpload {
        page,
        conversation,
        name,
        upload,
    });
    Ok(ticket)
}

/// The next piece of the file, as base64, starting at `offset`.
#[tauri::command]
fn ai_file_chunk(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    ticket: String,
    offset: u64,
    data: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    let mut slot = state.ai_upload.lock().unwrap();
    let pushed = match slot.as_mut() {
        Some(up) => up
            .upload
            .push(&ticket, offset, &data)
            .map_err(|_| NOT_ADDED.to_owned()),
        None => Err(NOT_ADDED.to_owned()),
    };
    if pushed.is_err() {
        // Half a file is never added: the page starts again.
        *slot = None;
    }
    pushed
}

/// All of it has come: the file is written into the Conversation's folder.
#[tauri::command]
async fn ai_file_finish(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    ticket: String,
) -> Result<AddedFile, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let up = state.ai_upload.lock().unwrap().take();
    let up = up.ok_or_else(|| NOT_ADDED.to_owned())?;
    let bytes = up
        .upload
        .finish(&ticket)
        .map_err(|_| NOT_ADDED.to_owned())?;
    // The name is taken under the lock, the bytes written outside it, and the file added under
    // it again (deleted instead if the Conversation was forgotten meanwhile).
    let reservation = state.conversations.lock().unwrap().reserve_for(
        up.page,
        &up.conversation,
        &up.name,
        bytes.len() as u64,
    )?;
    let path = reservation.path.clone();
    let written = tauri::async_runtime::spawn_blocking(move || {
        infall_claude_driver::conversation::write_new(&path, &bytes)
    })
    .await;
    let mut conversations = state.conversations.lock().unwrap();
    match written {
        Ok(Ok(())) => conversations.commit(reservation),
        _ => {
            conversations.cancel(reservation);
            Err(NOT_ADDED.to_owned())
        }
    }
}

/// Takes a file away from the Conversation, deleting it.
#[tauri::command]
fn ai_file_remove(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    conversation: String,
    id: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    state
        .conversations
        .lock()
        .unwrap()
        .remove_file(&conversation, &id);
    Ok(())
}

/// What the page is told of an opened folder: its name only.
#[derive(serde::Serialize)]
struct OpenedFolder {
    name: String,
}

/// The system's folder dialog; the chosen folder becomes the Conversation's, replacing an
/// earlier one. `None` when the Member cancelled.
#[tauri::command]
async fn ai_folder_open(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    conversation: String,
) -> Result<Option<OpenedFolder>, String> {
    check_bridge_caller(&webview, &state, &key)?;
    if !infall_claude_driver::conversation::is_conversation_id(&conversation) {
        return Err("The folder could not be opened.".to_owned());
    }
    // The page that asks: if it goes while the dialog is open, its choice is not taken.
    let page = state.conversations.lock().unwrap().page();
    let chosen = {
        let _dialog = DialogSlot::take(&state)?;
        let parent = webview.window();
        ask_path(&app, move || {
            rfd::AsyncFileDialog::new()
                .set_parent(&parent)
                .set_title("Choose a folder for Claude to read")
                .pick_folder()
        })
        .await?
    };
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    // Still the page that asked: one that came after it must not get its folder.
    check_bridge_caller(&webview, &state, &key)?;
    let home = app.path().home_dir().ok();
    let name = state.conversations.lock().unwrap().open_folder_for(
        page,
        &conversation,
        &chosen,
        home.as_deref(),
    )?;
    Ok(Some(OpenedFolder { name }))
}

#[tauri::command]
fn ai_folder_close(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    conversation: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    state
        .conversations
        .lock()
        .unwrap()
        .close_folder(&conversation);
    Ok(())
}

/// Deletes the Conversation's files and forgets its folder (New conversation).
#[tauri::command]
fn ai_forget(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    conversation: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    state.conversations.lock().unwrap().forget(&conversation);
    Ok(())
}

/// A message of the system's, over the window in front; `then` hears the answer.
fn say(
    app: &AppHandle,
    title: impl Into<String> + Send + 'static,
    text: String,
    buttons: rfd::MessageButtons,
    then: impl FnOnce(rfd::MessageDialogResult) + Send + 'static,
) {
    let parent = app
        .get_webview_window(MAIN_WINDOW)
        .or_else(|| app.get_webview_window(SETUP_WINDOW))
        .map(|w| w.as_ref().window());
    let _ = app.run_on_main_thread(move || {
        let mut dialog = rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title(title)
            .set_description(text)
            .set_buttons(buttons);
        if let Some(window) = &parent {
            dialog = dialog.set_parent(window);
        }
        let shown = dialog.show();
        #[cfg(target_os = "macos")]
        if let Some(Ok(window)) = parent.map(|window| window.ns_window()) {
            crate::quitting::question_lets_end(window);
        }
        std::thread::spawn(move || then(tauri::async_runtime::block_on(shown)));
    });
}

// ---- updates (docs/specs/release.md, section 11) -----------------------------------------

/// What the start screen says about an update: the version downloaded and ready, if any.
#[derive(serde::Serialize)]
struct UpdateView {
    version: String,
    notice: String,
}

/// The update that is ready to install, if any. Always `None` in a build without the updater.
#[tauri::command]
fn update_view(webview: Webview, state: State<'_, AppState>) -> Result<Option<UpdateView>, String> {
    check_setup_caller(&webview)?;
    let ready = state.update.lock().unwrap();
    Ok(ready.version().map(|version| UpdateView {
        notice: update::ready_notice(version),
        version: version.to_owned(),
    }))
}

/// "Restart to update": every Local Workspace is backed up, then the update is installed and
/// the app starts again as the new version. Only from the start screen, never while a
/// Workspace is open (the app's own question, asked over an open Workspace, leaves it first).
#[tauri::command]
async fn update_install(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    check_setup_caller(&webview)?;
    #[cfg(infall_updater)]
    {
        updating::install(&app, &state).await
    }
    #[cfg(not(infall_updater))]
    {
        let _ = (app, state);
        Err("This version of Infall does not update itself.".to_owned())
    }
}

/// Makes a backup of every Local Workspace now, as the automatic backups are made (the same
/// format, the same folder, the newest seven kept): what is done before an update is
/// installed. The first that fails stops it, with a sentence that names that Workspace.
#[cfg_attr(not(infall_updater), allow(dead_code))]
async fn back_up_every_workspace(app: &AppHandle) -> Result<(), String> {
    let locals: Vec<(Entry, PathBuf, PathBuf)> = {
        let ws = workspaces(app);
        let registry = ws.registry.lock().unwrap();
        registry
            .list()?
            .into_iter()
            .filter(|e| e.kind == Kind::Local)
            .map(|e| {
                let (db, dir) = (registry.db_path(&e.id), registry.backups_dir(&e.id));
                (e, db, dir)
            })
            .collect()
    };
    let state = app.state::<AppState>();
    for (entry, db, dir) in locals {
        // Never opened: nothing in it to lose.
        if !db.is_file() {
            continue;
        }
        backup_done(&state, &entry.id).await;
        let made = tauri::async_runtime::spawn_blocking(move || {
            portable::back_up_now(&db, &dir, now_ms() as i64, |db, dest| {
                export_workspace(db, dest).map_err(|e| e.to_string())
            })
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|made| made);
        match made {
            Ok(newest) => {
                let _ = workspaces(app)
                    .registry
                    .lock()
                    .unwrap()
                    .set_last_backup(&entry.id, newest);
            }
            Err(error) => {
                eprintln!("Infall: no backup of a workspace was made before the update: {error}");
                return Err(format!(
                    "“{}” could not be backed up, so the update was not installed. Nothing has \
                     changed; try again, or export that workspace first.",
                    entry.name
                ));
            }
        }
    }
    Ok(())
}

/// The updater itself: only in a build with it (see build.rs and `update`).
#[cfg(infall_updater)]
mod updating;
/// What installing an update takes.
#[cfg(infall_updater)]
type UpdatePackage = updating::Package;
#[cfg(not(infall_updater))]
type UpdatePackage = ();

// ---- Undo and Redo in the Edit menu (docs/specs/undo.md, decision 11; desktop.md, M15) ---
//
// The keys are the page's: the menu takes none it did not take before M15. Each item is,
// by `bridge::edit_item`, the app's own item naming the page's step while the main window
// has focus and its page names one, and otherwise the system's own item (macOS, Windows)
// or a greyed-out one (Linux, where GTK has no working system item).

/// The app's own items' key equivalents: those of the system's items they stand in for, so
/// that swapping one for the other changes no key. None on Linux: GTK lets a menu's keys go
/// before the focused web view, so a Ctrl+Z there would take text undo from every field.
fn step_keys(step: Step) -> Option<&'static str> {
    match step {
        Step::Undo if cfg!(target_os = "macos") => Some("Cmd+Z"),
        Step::Redo if cfg!(target_os = "macos") => Some("Cmd+Shift+Z"),
        Step::Undo if cfg!(windows) => Some("Ctrl+Z"),
        Step::Redo if cfg!(windows) => Some("Ctrl+Y"),
        _ => None,
    }
}

struct EditSlot {
    step: Step,
    /// Its place at the top of the Edit menu.
    index: usize,
    own: MenuItem<Wry>,
    /// The system's own item; none on Linux.
    system: Option<PredefinedMenuItem<Wry>>,
}

impl EditSlot {
    fn new(app: &AppHandle, step: Step, id: &str, index: usize) -> tauri::Result<EditSlot> {
        let mut own = MenuItemBuilder::with_id(id, step.verb()).enabled(false);
        if let Some(keys) = step_keys(step) {
            own = own.accelerator(keys);
        }
        let system = match step {
            _ if cfg!(target_os = "linux") => None,
            Step::Undo => Some(PredefinedMenuItem::undo(app, None)?),
            Step::Redo => Some(PredefinedMenuItem::redo(app, None)?),
        };
        Ok(EditSlot {
            step,
            index,
            own: own.build(app)?,
            system,
        })
    }

    /// Makes the item `item`, which until now was `before` (`None`: as built).
    fn show(&self, edit: &Submenu<Wry>, item: &EditItem, before: Option<&EditItem>) {
        let own = match item {
            EditItem::Step(title) => {
                let _ = self.own.set_text(bridge::menu_text(title));
                let _ = self.own.set_enabled(true);
                true
            }
            EditItem::Off => {
                let _ = self.own.set_text(self.step.verb());
                let _ = self.own.set_enabled(false);
                true
            }
            EditItem::System => false,
        };
        let Some(system) = &self.system else {
            return;
        };
        // Never both at once: they have the same key.
        let own_shown = matches!(before, Some(EditItem::Step(_) | EditItem::Off));
        if own && !own_shown {
            let _ = edit.remove(system);
            let _ = edit.insert(&self.own, self.index);
        } else if !own && own_shown {
            let _ = edit.remove(&self.own);
            let _ = edit.insert(system, self.index);
        }
    }
}

/// The Edit menu's Undo and Redo, managed as app state once the menu is built.
struct EditMenu {
    edit: Submenu<Wry>,
    slots: [EditSlot; 2],
    /// What the page last said, and what each item is now (`None`: as built).
    shown: Mutex<(UndoSteps, [Option<EditItem>; 2])>,
}

impl EditMenu {
    /// The Edit menu: Undo and Redo, then what `below` adds.
    fn build(
        app: &AppHandle,
        below: impl FnOnce(SubmenuBuilder<'_, Wry, AppHandle>) -> SubmenuBuilder<'_, Wry, AppHandle>,
    ) -> tauri::Result<Submenu<Wry>> {
        let slots = [
            EditSlot::new(app, Step::Undo, UNDO, 0)?,
            EditSlot::new(app, Step::Redo, REDO, 1)?,
        ];
        let mut edit = SubmenuBuilder::new(app, "Edit");
        for slot in &slots {
            edit = match &slot.system {
                Some(system) => edit.item(system),
                None => edit.item(&slot.own),
            };
        }
        let edit = below(edit).build()?;
        app.manage(EditMenu {
            edit: edit.clone(),
            slots,
            shown: Mutex::default(),
        });
        Ok(edit)
    }

    /// What the main window's page said (nothing, when it went away).
    fn page_said(app: &AppHandle, steps: UndoSteps) {
        Self::refresh(app, Some(steps), None);
    }

    /// The main window gained or lost focus.
    fn main_focused(app: &AppHandle, focused: bool) {
        Self::refresh(app, None, Some(focused));
    }

    /// On the main thread, where the menu lives (and where every caller already is: commands
    /// without `async`, menu, window and page events run there, so this happens at once).
    fn refresh(app: &AppHandle, steps: Option<UndoSteps>, focused: Option<bool>) {
        let app = app.clone();
        let _ = app.clone().run_on_main_thread(move || {
            let Some(menu) = app.try_state::<EditMenu>() else {
                return;
            };
            let mut shown = menu.shown.lock().unwrap();
            if let Some(steps) = steps {
                shown.0 = steps;
            }
            let named = shown.0 != UndoSteps::default();
            let focused = named
                && focused.unwrap_or_else(|| {
                    app.get_webview_window(MAIN_WINDOW)
                        .and_then(|main| main.is_focused().ok())
                        .unwrap_or(false)
                });
            for (i, slot) in menu.slots.iter().enumerate() {
                let item =
                    bridge::edit_item(shown.0.get(slot.step), focused, slot.system.is_some());
                if shown.1[i].as_ref() != Some(&item) {
                    slot.show(&menu.edit, &item, shown.1[i].as_ref());
                    shown.1[i] = Some(item);
                }
            }
        });
    }
}

/// The app's own Undo or Redo was chosen: the main window's page does it (see
/// `bridge::page_step_script`), if that window still shows the open Workspace.
fn page_step(app: &AppHandle, step: Step) {
    let Some(main) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let origin = app.state::<AppState>().granted.lock().unwrap().clone();
    let on_origin = matches!(
        (main.url().ok(), origin),
        (Some(page), Some(origin)) if address::same_origin(&page, &origin)
    );
    if on_origin {
        let _ = main.eval(bridge::page_step_script(step));
    }
}

/// Is the `claude` command available on this machine (`claude --version`).
#[tauri::command]
async fn claude_status(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
) -> Result<Status, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let missing = Status {
        installed: false,
        version: None,
    };
    let status = tauri::async_runtime::spawn_blocking(|| {
        infall_claude_driver::locate().map(|bin| Driver::new(bin).status())
    })
    .await;
    Ok(status.ok().flatten().unwrap_or(missing))
}

/// One turn. Every outcome is reported as an event; the command itself only fails when the
/// caller is not allowed.
#[tauri::command]
async fn claude_send(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    request: SendRequest,
    on_event: Channel<AiEvent>,
) -> Result<(), String> {
    let origin = check_bridge_caller(&webview, &state, &key)?;
    let fail = |message: &str| {
        let _ = on_event.send(AiEvent::Error {
            message: message.to_owned(),
        });
        Ok(())
    };
    let (id, conversation, mut request) = match bridge::validate(request, &origin) {
        Ok(valid) => valid,
        Err(message) => return fail(&message),
    };
    // A Conversation with files or a folder: what the run may read (M21). Without one, or
    // with nothing in it, the run is as before.
    request.access = match conversation {
        None => None,
        Some(c) => match state.conversations.lock().unwrap().access(&c) {
            Ok(access) => access,
            // A Conversation with files is never run as a plain one.
            Err(sentence) => return fail(&sentence),
        },
    };
    // A session that read files is never resumed without them.
    let held = app.state::<HeldState>();
    if let Some(sentence) = held.0.lock().unwrap().refusal(&request) {
        return fail(sentence);
    }
    let with_files = request.access.is_some();
    let Some(bin) = infall_claude_driver::locate() else {
        return fail("Claude Code is not installed on this computer.");
    };
    let cancel = Cancel::new();
    let slot = {
        let mut active = state.run.0.lock().unwrap();
        if active.is_some() {
            return fail("Another answer is still being written.");
        }
        *active = Some((id, cancel.clone()));
        RunSlot(state.run.clone())
    };
    let events = on_event.clone();
    let recorder = app.clone();
    let finished = tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        Driver::new(bin).run(&request, &cancel, &mut |event| {
            // Kept before the page hears of the session, so it can never resume it unseen.
            if with_files
                && let AiEvent::Done {
                    session: Some(id), ..
                } = &event
            {
                let held = recorder.state::<HeldState>();
                if held.0.lock().unwrap().record(id).is_err() {
                    let _ = events.send(AiEvent::Error {
                        message: "Infall could not keep a note of this Conversation's files."
                            .to_owned(),
                    });
                    return;
                }
            }
            let _ = events.send(event);
        });
    })
    .await;
    if finished.is_err() {
        return fail("Claude Code could not be run.");
    }
    Ok(())
}

/// Stops the run with this id, if it is the one in progress.
#[tauri::command]
fn claude_cancel(
    webview: Webview,
    state: State<'_, AppState>,
    key: String,
    id: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    if let Some((active, cancel)) = state.run.0.lock().unwrap().as_ref()
        && *active == id
    {
        cancel.cancel();
    }
    Ok(())
}

// ---- the Runner, for the server's pages ------------------------------------------------
//
// A page can read the status, ask for the settings window, ask for a Run and cancel it.
// None of these commands takes an interpreter, a folder or an approval.

/// The interpreter and folder Runs would use.
#[tauri::command]
async fn runner_status(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<infall_runner::Status, String> {
    check_bridge_caller(&webview, &state, &key)?;
    let runner = runner(&app);
    tauri::async_runtime::spawn_blocking(move || runner.status())
        .await
        .map_err(|_| "The Runner could not be asked.".to_owned())
}

/// Opens the app's own Runner settings window; returns when it has been closed. `lang`: a
/// language a Run is in, to be shown set up (or ready to be set up) there. A name, nothing
/// more: the window shows it as text.
#[tauri::command]
async fn runner_configure(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    lang: Option<String>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    let runner = runner(&app);
    // Only when nothing else (a Run) is asking already.
    let asks = lang
        .filter(|l| infall_runner::toolchains::valid_id(l))
        .filter(|_| runner.asking().is_none());
    if let Some(lang) = &asks {
        runner.set_asking(Some(infall_runner::Ask::Lang(lang.clone())));
    }
    let opened = open_runner_settings(&app);
    if opened.is_ok() {
        let open = state.runner_settings.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || open.wait_closed(None)).await;
    }
    if asks.is_some() && matches!(runner.asking(), Some(infall_runner::Ask::Lang(_))) {
        runner.set_asking(None);
    }
    opened.map_err(|_| "The window could not be opened.".to_owned())
}

/// One Run, as the Workspace the main window shows asked for it. Every outcome is reported
/// as an event.
async fn start_run(
    app: AppHandle,
    state: State<'_, AppState>,
    request: infall_runner::RunRequest,
    on_event: Channel<infall_runner::RunEvent>,
) -> Result<(), String> {
    // The Workspace approvals are remembered for is the one the app opened, not anything
    // the page says about itself.
    let workspace = state
        .open
        .lock()
        .unwrap()
        .as_ref()
        .map(|open| open.approvals.clone());
    let Some(workspace) = workspace else {
        let _ = on_event.send(infall_runner::RunEvent::Error {
            reason: infall_runner::Reason::Failed,
            message: "The Run could not be carried out.".to_owned(),
        });
        return Ok(());
    };
    let runner = runner(&app);
    let windows = RunnerWindows(app.clone());
    let events = on_event.clone();
    let finished = tauri::async_runtime::spawn_blocking(move || {
        runner.run(request, &workspace, &windows, &mut |event| {
            let _ = events.send(event);
        });
    })
    .await;
    if finished.is_err() {
        let _ = on_event.send(infall_runner::RunEvent::Error {
            reason: infall_runner::Reason::Failed,
            message: "The Run could not be carried out.".to_owned(),
        });
    }
    Ok(())
}

/// A Run of Python code in the default environment: `runner.run`, exactly as in M8. The
/// code is executed only if the Member approves it in the app's own window (or approved the
/// same code in this Workspace before): see `infall_runner`. A request naming another language
/// is refused here, never run as Python: such a Run is asked for with `runner_start`.
#[tauri::command]
async fn runner_run(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    mut request: infall_runner::RunRequest,
    on_event: Channel<infall_runner::RunEvent>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    if request
        .lang
        .as_deref()
        .is_some_and(|lang| lang != infall_runner::toolchains::PYTHON)
    {
        let _ = on_event.send(infall_runner::RunEvent::Error {
            reason: infall_runner::Reason::Failed,
            message: "This Run is not in Python, and was not asked for as such.".to_owned(),
        });
        return Ok(());
    }
    request.lang = None;
    request.env = None;
    start_run(app, state, request, on_event).await
}

/// A Run that names its language and, for Python and Q#, its environment (`runner.start`,
/// M19 and M19b). Names only: what they start is decided by this device's settings, and the
/// code is executed only after the Member's approval, as for `runner_run`.
#[tauri::command]
async fn runner_start(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    request: infall_runner::RunRequest,
    on_event: Channel<infall_runner::RunEvent>,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    start_run(app, state, request, on_event).await
}

/// Stops the Run with this id, if it is the one in progress.
#[tauri::command]
fn runner_cancel(
    webview: Webview,
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    id: String,
) -> Result<(), String> {
    check_bridge_caller(&webview, &state, &key)?;
    runner(&app).cancel(&id);
    Ok(())
}

// ---- commands of the approval window ---------------------------------------------------
//
// Callable only from the app's own approval window (its capability, and the check below).
// The question a window may see and answer is the one in its label.

fn check_approval_caller(webview: &Webview) -> Result<u64, String> {
    bridge::check_approval_caller(webview.label(), webview.url().ok().as_ref())
}

/// What the window shows: the code, where it came from, where it would run.
#[tauri::command]
fn approval_view(webview: Webview, app: AppHandle) -> Result<ApprovalView, String> {
    let ticket = check_approval_caller(&webview)?;
    runner(&app)
        .approval_view(ticket)
        .map(|view| (*view).clone())
        .ok_or_else(|| "This question is no longer open.".to_owned())
}

/// The Member's answer. The window closes, except when "Run" came too soon to be meant.
#[tauri::command]
fn approval_decide(webview: Webview, app: AppHandle, run: bool) -> Result<(), String> {
    let ticket = check_approval_caller(&webview)?;
    if let Err(DecideError::TooSoon) = runner(&app).approval_decide(ticket, run) {
        return Err("Read the code first, then choose.".to_owned());
    }
    // Answered, or no longer open: either way this window is done.
    if let Some(window) = app.get_webview_window(webview.label()) {
        let _ = window.destroy();
    }
    Ok(())
}

// ---- commands of the Runner settings window --------------------------------------------

fn check_settings_caller(webview: &Webview) -> Result<(), String> {
    bridge::check_settings_caller(webview.label(), webview.url().ok().as_ref())
}

fn close_runner_settings(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW) {
        let _ = window.close();
    }
}

/// The current choices, and the interpreters, environments and programs found on this
/// computer. `refresh` ("Check again"): look for them again (slow: it asks the Member's shell
/// and each candidate); otherwise what was found when the window last looked.
#[tauri::command]
async fn runner_settings_view(
    webview: Webview,
    app: AppHandle,
    refresh: Option<bool>,
) -> Result<SettingsView, String> {
    check_settings_caller(&webview)?;
    let runner = runner(&app);
    tauri::async_runtime::spawn_blocking(move || runner.settings_view(refresh.unwrap_or(false)))
        .await
        .map_err(|_| "Infall could not look for Python on this computer.".to_owned())
}

/// One change made in the window (an environment, a name, Q#, a language); the window stays
/// open and reads the view again.
#[tauri::command]
async fn runner_settings_change(
    webview: Webview,
    app: AppHandle,
    change: infall_runner::Change,
) -> Result<(), String> {
    check_settings_caller(&webview)?;
    let runner = runner(&app);
    tauri::async_runtime::spawn_blocking(move || runner.settings_change(change))
        .await
        .map_err(|_| "The settings could not be checked. Try again.".to_owned())?
}

/// Checks and saves the Member's choice, then closes the window.
#[tauri::command]
async fn runner_settings_save(
    webview: Webview,
    app: AppHandle,
    python: Option<String>,
    folder: Option<String>,
) -> Result<(), String> {
    check_settings_caller(&webview)?;
    let runner = runner(&app);
    tauri::async_runtime::spawn_blocking(move || {
        runner.settings_save(python.as_deref(), folder.as_deref())
    })
    .await
    .map_err(|_| "The settings could not be checked. Try again.".to_owned())??;
    close_runner_settings(&app);
    Ok(())
}

/// Forgets every remembered approval.
#[tauri::command]
fn runner_settings_forget(webview: Webview, app: AppHandle) -> Result<(), String> {
    check_settings_caller(&webview)?;
    runner(&app).forget_approvals()
}

/// Closes the window without saving.
#[tauri::command]
fn runner_settings_close(webview: Webview, app: AppHandle) -> Result<(), String> {
    check_settings_caller(&webview)?;
    close_runner_settings(&app);
    Ok(())
}
