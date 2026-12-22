//! # xshare-desktop
//!
//! Tauri 2 desktop shell and desktop platform adapter (T-008).
//!
//! ## Boundaries
//! - Translates desktop OS facilities (file and folder dialogs, drag-and-drop
//!   paths, app data folders, keychain, app lifecycle) into `xshare-core`
//!   commands, and forwards core events to the webview.
//! - Contains no protocol, networking or transfer logic.
//!
//! ## Profiles
//! `XSHARE_PROFILE=<name>` (letters, digits, `-`, `_`) selects a separate
//! identity, trust list and settings, so two instances can run on one machine
//! for testing. The second instance listens on a random port when 47800 is taken.

mod commands;
mod settings;
mod state;

use std::sync::Arc;

use tauri::{Emitter as _, Manager, RunEvent};
use xshare_identity::OsKeyringStore;

pub use settings::Settings;
pub use state::{AppSnapshot, DesktopState, EVENT_CORE, EVENT_RESYNC, Environment, FileInfo};

/// Keychain service prefix for the identity key.
const KEYCHAIN_SERVICE: &str = "dev.xshare.desktop";

fn profile() -> String {
    std::env::var("XSHARE_PROFILE")
        .ok()
        .filter(|p| {
            !p.is_empty()
                && p.len() <= 32
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .unwrap_or_else(|| "default".into())
}

/// Starts the Tauri application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let profile = profile();
            let paths = app.path();
            let data_dir = paths.app_data_dir()?.join("profiles").join(&profile);
            let service = if profile == "default" {
                KEYCHAIN_SERVICE.to_owned()
            } else {
                format!("{KEYCHAIN_SERVICE}.{profile}")
            };
            let mut default_settings =
                Settings::defaults(paths.download_dir().ok(), paths.home_dir().ok());
            if profile != "default" {
                default_settings.display_name =
                    format!("{} ({profile})", default_settings.display_name);
            }
            let env = Environment {
                profile,
                data_dir,
                secret_store: Arc::new(OsKeyringStore::new(service)),
                listen: vec![
                    "0.0.0.0:47800".parse().expect("valid address"),
                    "0.0.0.0:0".parse().expect("valid address"),
                ],
                discovery: true,
                default_settings,
            };
            let handle = app.handle().clone();
            let emit: state::Emitter = Arc::new(move |name, payload| {
                let _ = handle.emit(name, payload);
            });
            let state = tauri::async_runtime::block_on(DesktopState::start(env, emit))
                .map_err(|e| format!("XShare could not start: {}", e.message))?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::set_visible,
            commands::refresh_discovery,
            commands::update_settings,
            commands::describe_files,
            commands::send_files,
            commands::retry_transfer,
            commands::accept_transfer,
            commands::reject_transfer,
            commands::cancel_transfer,
            commands::connect_manual,
            commands::begin_pairing,
            commands::confirm_pairing,
            commands::forget_device,
            commands::block_device,
            commands::my_add_code,
            commands::connect_from_code,
            commands::clear_history,
            commands::forget_history,
            commands::open_transfer_file,
            commands::show_transfer_file,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the XShare desktop application");

    app.run(|handle, event| {
        if let RunEvent::Exit = event
            && let Some(state) = handle.try_state::<Arc<DesktopState>>()
        {
            // Withdraw the announcement and tell peers about cancelled transfers.
            tauri::async_runtime::block_on(state.shutdown());
        }
    });
}
