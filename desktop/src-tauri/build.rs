use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "src/update_endpoint.rs"]
mod update_endpoint;

fn main() {
    embed_web_ui();
    updater();

    // Declaring the app's commands gives each one a permission (`allow-<command>`), so that
    // nothing can call them unless a capability grants it: the start screen gets the
    // Workspace commands (capabilities/setup.json), the origin of the open Workspace gets
    // the bridge commands (a capability added at run time, see src/shell.rs), and the
    // Runner's two local windows get theirs (capabilities/runner-*.json).
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            // The start screen (docs/specs/local.md, Contract C).
            "start_view",
            "workspace_create",
            "workspace_connect",
            "workspace_open",
            "workspace_rename",
            "workspace_remove",
            // Workspace files and backups (docs/specs/portability.md, Contract C).
            "workspace_export",
            "workspace_import",
            "workspace_reveal",
            // Moving a Local Workspace onto a Team server (docs/specs/team-move.md, Contract C).
            "workspace_move",
            "workspace_move_cancel",
            // Updates (docs/specs/release.md, section 11): what is ready, and installing it.
            "update_view",
            "update_install",
            // The bridge.
            "claude_status",
            "claude_send",
            "claude_cancel",
            "switch_workspace",
            // What the page says when it is asked before the Workspace is left (desktop.md).
            "leaving_said",
            // Saving a file and printing the page (docs/specs/portability.md, Contract D).
            "save_file",
            "print_page",
            // What the page's Undo and Redo would do, for the Edit menu (docs/specs/undo.md).
            "undo_state",
            // Whether the main window is fullscreen, for the top bar (desktop.md).
            "window_fullscreen",
            // The page's interface scale, which the traffic lights follow (macOS; desktop.md).
            "chrome_scale",
            // Handing a moved Workspace's file to its Team server's page, and saving a file
            // the page made (docs/specs/team-move.md, Contract C; desktop.md, M18).
            "move_handover",
            "move_file_chunk",
            "move_send",
            "move_send_stop",
            "move_done",
            "save_binary_begin",
            "save_binary_chunk",
            "save_binary_finish",
            // PDFs: a folder the Member picks and the PDFs inside it, and a PDF opened in the
            // system's viewer (docs/specs/pdf-sources.md, decision 10; desktop.md, M19).
            "pick_folder",
            "folder_file_chunk",
            "open_external_finish",
            // Files and a folder for an AI Conversation (desktop.md, M21).
            "ai_file_begin",
            "ai_file_chunk",
            "ai_file_finish",
            "ai_file_remove",
            "ai_folder_open",
            "ai_folder_close",
            "ai_forget",
            // The Runner, for the server's pages: status, open the settings, ask for a Run
            // (`runner_start`: one that names its language and environment, M19 and M19b),
            // cancel it. Nothing that chooses an interpreter or approves.
            "runner_status",
            "runner_configure",
            "runner_run",
            "runner_start",
            "runner_cancel",
            // The approval window (capabilities/runner-approval.json).
            "approval_view",
            "approval_decide",
            // The Runner settings window (capabilities/runner-settings.json).
            "runner_settings_view",
            "runner_settings_save",
            "runner_settings_change",
            "runner_settings_forget",
            "runner_settings_close",
        ]));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}

/// The updater (docs/specs/release.md, section 11) is in the app only when it is built with
/// the `updater` feature and both `INFALL_UPDATE_PUBKEY` (the feed's public key, from `tauri
/// signer generate`) and `INFALL_UPDATE_URL` (the address of its `latest.json`) are set; then
/// `cfg(infall_updater)` is on. Otherwise the app has no updater and says nothing.
/// `INFALL_UPDATE_BETA_URL` (the feed of beta builds) and `INFALL_BUILD` (this build's number)
/// are optional: without the first the app offers no beta builds.
fn updater() {
    println!("cargo::rustc-check-cfg=cfg(infall_updater)");
    println!("cargo:rerun-if-env-changed=INFALL_UPDATE_PUBKEY");
    println!("cargo:rerun-if-env-changed=INFALL_UPDATE_URL");
    println!("cargo:rerun-if-env-changed=INFALL_UPDATE_BETA_URL");
    println!("cargo:rerun-if-env-changed=INFALL_BUILD");
    let given = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let feature = std::env::var_os("CARGO_FEATURE_UPDATER").is_some();
    match (
        feature,
        given("INFALL_UPDATE_PUBKEY"),
        given("INFALL_UPDATE_URL"),
    ) {
        (false, ..) => {}
        (true, Some(_), Some(url)) => {
            if !update_endpoint::endpoint_allowed(&url) {
                panic!(
                    "\n\nINFALL_UPDATE_URL must be an https:// address (or http:// to this \
                     computer, for a test): {url}\n\n"
                );
            }
            // The feed of beta builds is optional; given, it is held to the same rule.
            if let Some(beta) = given("INFALL_UPDATE_BETA_URL")
                && !update_endpoint::endpoint_allowed(&beta)
            {
                panic!(
                    "\n\nINFALL_UPDATE_BETA_URL must be an https:// address (or http:// to this \
                     computer, for a test): {beta}\n\n"
                );
            }
            if let Some(build) = given("INFALL_BUILD")
                && build.parse::<u64>().is_err()
            {
                panic!("\n\nINFALL_BUILD must be a number (the commit's time): {build}\n\n");
            }
            if update_endpoint::is_loopback_http(&url) {
                println!(
                    "cargo:warning=the updater reads its feed over plain http from this computer \
                     ({url}): a build for testing only"
                );
            }
            println!("cargo:rustc-cfg=infall_updater");
        }
        (true, ..) => println!(
            "cargo:warning=the `updater` feature is on, but INFALL_UPDATE_PUBKEY or \
             INFALL_UPDATE_URL is not set: built without an updater"
        ),
    }
}

/// The built web UI (`web/dist`) goes inside the binary: a Local Workspace's server serves
/// it from a copy the app unpacks (src/webui.rs). Writes `web_dist.rs` into `OUT_DIR`: the
/// list of files, each one `include_bytes!`, and a digest of them all.
fn embed_web_ui() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = manifest.join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    if !dist.join("index.html").is_file() {
        panic!(
            "\n\nThe desktop app carries the built web UI, and there is none at {}.\n\
             Build it first: `npm ci && npm run build` in the repository's web/ directory.\n\n",
            dist.display()
        );
    }
    let dist = dist.canonicalize().expect("web/dist can be resolved");

    let mut files = Vec::new();
    collect(&dist, &dist, &mut files);
    files.sort();

    // FNV-1a over every path and its contents: enough to tell one build of the UI from
    // another, which is all it is used for.
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            digest ^= u64::from(*b);
            digest = digest.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (relative, path) in &files {
        let bytes = fs::read(path).expect("a file of web/dist can be read");
        feed(relative.as_bytes());
        feed(&(bytes.len() as u64).to_le_bytes());
        feed(&bytes);
        writeln!(
            code,
            "    ({relative:?}, include_bytes!({:?})),",
            path.to_str().expect("the path of web/dist is valid UTF-8")
        )
        .unwrap();
    }
    code.push_str("];\n");
    writeln!(code, "pub const DIGEST: &str = \"{digest:016x}\";").unwrap();

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("web_dist.rs");
    fs::write(out, code).expect("OUT_DIR is writable");
}

/// Every file under `dir`, with its path relative to `root` written with `/`.
fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(dir).expect("web/dist can be listed") {
        let path = entry.expect("web/dist can be listed").path();
        let kind = fs::symlink_metadata(&path).expect("web/dist can be read");
        if kind.is_dir() {
            collect(root, &path, files);
        } else if kind.is_file() {
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_str().expect("file names are valid UTF-8"))
                .collect::<Vec<_>>()
                .join("/");
            if relative == ".DS_Store" || relative.ends_with("/.DS_Store") {
                continue;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            files.push((relative, path));
        }
    }
}
