//! Tauri commands: thin wrappers over [`DesktopState`]. Errors cross the
//! bridge as `{ code, message }` (`CoreError`).

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use xshare_core::{
    CoreError, DeviceId, DeviceSummary, PairingChallenge, PairingResult, ReceivingInfo, TransferId,
};

use crate::settings::Settings;
use crate::state::{AppSnapshot, DesktopState, FileInfo};

type Desktop<'a> = State<'a, Arc<DesktopState>>;

#[tauri::command]
pub(crate) async fn get_snapshot(state: Desktop<'_>) -> Result<AppSnapshot, CoreError> {
    state.snapshot().await
}

#[tauri::command]
pub(crate) async fn set_visible(
    state: Desktop<'_>,
    visible: bool,
) -> Result<Option<ReceivingInfo>, CoreError> {
    state.set_visible(visible).await
}

#[tauri::command]
pub(crate) async fn refresh_discovery(state: Desktop<'_>) -> Result<(), CoreError> {
    state.refresh_discovery().await
}

#[tauri::command]
pub(crate) async fn update_settings(
    state: Desktop<'_>,
    settings: Settings,
) -> Result<AppSnapshot, CoreError> {
    state.update_settings(settings).await
}

#[tauri::command]
pub(crate) fn describe_files(paths: Vec<PathBuf>) -> Vec<FileInfo> {
    DesktopState::describe_files(&paths)
}

#[tauri::command]
pub(crate) async fn send_files(
    state: Desktop<'_>,
    device_id: DeviceId,
    paths: Vec<PathBuf>,
    allow_unpaired: bool,
) -> Result<TransferId, CoreError> {
    state.send_files(device_id, paths, allow_unpaired).await
}

#[tauri::command]
pub(crate) async fn retry_transfer(
    state: Desktop<'_>,
    transfer_id: TransferId,
) -> Result<TransferId, CoreError> {
    state.retry_transfer(transfer_id).await
}

#[tauri::command]
pub(crate) async fn accept_transfer(
    state: Desktop<'_>,
    transfer_id: TransferId,
    folder: Option<PathBuf>,
) -> Result<(), CoreError> {
    state.accept_transfer(transfer_id, folder).await
}

#[tauri::command]
pub(crate) async fn reject_transfer(
    state: Desktop<'_>,
    transfer_id: TransferId,
) -> Result<(), CoreError> {
    state.reject_transfer(transfer_id).await
}

#[tauri::command]
pub(crate) async fn cancel_transfer(
    state: Desktop<'_>,
    transfer_id: TransferId,
) -> Result<(), CoreError> {
    state.cancel_transfer(transfer_id).await
}

#[tauri::command]
pub(crate) async fn connect_manual(
    state: Desktop<'_>,
    address: String,
) -> Result<DeviceSummary, CoreError> {
    state.connect_manual(address).await
}

#[tauri::command]
pub(crate) async fn begin_pairing(
    state: Desktop<'_>,
    device_id: DeviceId,
) -> Result<PairingChallenge, CoreError> {
    state.begin_pairing(device_id).await
}

#[tauri::command]
pub(crate) async fn confirm_pairing(
    state: Desktop<'_>,
    device_id: DeviceId,
    confirm: bool,
) -> Result<PairingResult, CoreError> {
    state.confirm_pairing(device_id, confirm).await
}

#[tauri::command]
pub(crate) async fn forget_device(
    state: Desktop<'_>,
    device_id: DeviceId,
) -> Result<(), CoreError> {
    state.forget_device(device_id).await
}

#[tauri::command]
pub(crate) fn my_add_code(state: Desktop<'_>) -> Result<String, CoreError> {
    state.my_add_code()
}

#[tauri::command]
pub(crate) async fn connect_from_code(
    state: Desktop<'_>,
    code: String,
) -> Result<DeviceSummary, CoreError> {
    state.connect_from_code(code).await
}

#[tauri::command]
pub(crate) async fn clear_history(state: Desktop<'_>) -> Result<(), CoreError> {
    state.clear_history().await
}

#[tauri::command]
pub(crate) async fn forget_history(
    state: Desktop<'_>,
    device_id: DeviceId,
) -> Result<(), CoreError> {
    state.forget_history(device_id).await
}

/// Opens a file of a recorded transfer with its default app.
#[tauri::command]
pub(crate) async fn open_transfer_file(
    app: AppHandle,
    state: Desktop<'_>,
    transfer_id: TransferId,
    name: String,
) -> Result<(), CoreError> {
    let path = state.transfer_file_path(transfer_id, &name).await?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(opener_error)
}

/// Shows a file of a recorded transfer in Finder / Explorer / the file manager.
#[tauri::command]
pub(crate) async fn show_transfer_file(
    app: AppHandle,
    state: Desktop<'_>,
    transfer_id: TransferId,
    name: String,
) -> Result<(), CoreError> {
    let path = state.transfer_file_path(transfer_id, &name).await?;
    app.opener().reveal_item_in_dir(path).map_err(opener_error)
}

fn opener_error(e: tauri_plugin_opener::Error) -> CoreError {
    CoreError::new(
        xshare_core::CoreErrorCode::UnsupportedPlatformFeature,
        format!("couldn't open it: {e}"),
    )
}

#[tauri::command]
pub(crate) async fn block_device(state: Desktop<'_>, device_id: DeviceId) -> Result<(), CoreError> {
    state.block_device(device_id).await
}
