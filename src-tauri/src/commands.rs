//! Tauri command surface. Each handler is thin: validate, hand off, return.
//!
//! Commands are `async` on purpose. Tauri runs synchronous commands on the main
//! thread, so even a 50 ms search over millions of nodes would stutter the
//! window; async ones run on the runtime's pool, and anything heavier is pushed
//! to `spawn_blocking`.

use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{
    clean::{self, rules::RuleInfo, CleanReport, CleanRequest, CleanScanOptions},
    error::{AppError, AppResult},
    memory::{self, MemoryArea, MemoryClearReport, MemoryStatus},
    platform::{self, DriveInfo},
    scan::{
        self,
        query::{self, DirListing, ExtensionStat, SearchHit},
        tree::{validate_root, NodeId},
    },
    state::AppState,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub os: String,
    pub elevated: bool,
    /// In-app relaunch is offered only in release builds; see `relaunch_as_admin`.
    pub can_relaunch_elevated: bool,
    pub debug_build: bool,
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Other(format!("background task failed: {e}")))?
}

#[tauri::command]
pub async fn app_info(app: AppHandle) -> AppResult<AppInfo> {
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        os: std::env::consts::OS.into(),
        elevated: platform::is_elevated(),
        can_relaunch_elevated: cfg!(windows) && !cfg!(debug_assertions),
        debug_build: cfg!(debug_assertions),
    })
}

#[tauri::command]
pub async fn list_drives() -> AppResult<Vec<DriveInfo>> {
    // GetVolumeInformation can block for seconds on a sleeping network drive.
    blocking(|| Ok(platform::list_drives())).await
}

#[tauri::command]
pub async fn start_tree_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<u64> {
    let root = validate_root(&PathBuf::from(&path))?;
    let (id, cancel) = state.start_job();
    scan::spawn(app, id, root, cancel);
    Ok(id)
}

#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, job_id: u64) -> AppResult<bool> {
    Ok(state.cancel_job(job_id))
}

#[tauri::command]
pub async fn release_tree(state: State<'_, AppState>, scan_id: u64) -> AppResult<()> {
    state.trees.lock().expect("tree lock").remove(&scan_id);
    Ok(())
}

#[tauri::command]
pub async fn tree_list(
    state: State<'_, AppState>,
    scan_id: u64,
    node_id: NodeId,
    limit: Option<usize>,
) -> AppResult<DirListing> {
    let tree = state.tree(scan_id)?;
    query::list_dir(&tree, node_id, limit.unwrap_or(500).clamp(1, 5000))
}

#[tauri::command]
pub async fn tree_search(
    state: State<'_, AppState>,
    scan_id: u64,
    query: String,
    within: Option<NodeId>,
    limit: Option<usize>,
) -> AppResult<Vec<SearchHit>> {
    let tree = state.tree(scan_id)?;
    blocking(move || {
        query::search(
            &tree,
            &query,
            within.unwrap_or(0),
            limit.unwrap_or(200).clamp(1, 2000),
        )
    })
    .await
}

#[tauri::command]
pub async fn tree_extensions(
    state: State<'_, AppState>,
    scan_id: u64,
    node_id: NodeId,
    limit: Option<usize>,
) -> AppResult<Vec<ExtensionStat>> {
    let tree = state.tree(scan_id)?;
    blocking(move || query::extensions(&tree, node_id, limit.unwrap_or(10).clamp(1, 100))).await
}

#[tauri::command]
pub async fn clean_rules() -> AppResult<Vec<RuleInfo>> {
    Ok(clean::rule_catalog())
}

#[tauri::command]
pub async fn start_clean_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    options: CleanScanOptions,
) -> AppResult<u64> {
    for root in &options.artifact_roots {
        validate_root(&PathBuf::from(root))?;
    }
    let (id, cancel) = state.start_job();
    // Only the newest discovery is ever cleaned from; drop older ones early so
    // their (possibly large) file lists don't linger.
    state.clean_scans.lock().expect("clean lock").clear();
    clean::spawn_scan(app, id, options, cancel);
    Ok(id)
}

#[tauri::command]
pub async fn run_clean(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CleanRequest,
) -> AppResult<CleanReport> {
    let scan = state.clean_scan(request.scan_id)?;
    let (job_id, cancel) = state.start_job();
    let app2 = app.clone();
    let result = blocking(move || clean::run(&app2, job_id, &scan, &request, &cancel)).await;
    state.finish_job(job_id);
    result
}

#[tauri::command]
pub async fn memory_status() -> AppResult<MemoryStatus> {
    memory::status()
}

#[tauri::command]
pub async fn clear_memory(areas: Vec<MemoryArea>) -> AppResult<MemoryClearReport> {
    // Flushing the modified list waits on disk writes.
    blocking(move || memory::clear(&areas)).await
}

/// Restarts the app elevated through UAC and quits this instance.
///
/// Refused in debug builds: the dev binary is a child of `tauri dev`, which
/// tears down the Vite server when its child exits, so the elevated copy would
/// open on a dead dev URL. For development, start the terminal as admin.
#[tauri::command]
pub async fn relaunch_as_admin(app: AppHandle) -> AppResult<()> {
    if cfg!(debug_assertions) {
        return Err(AppError::NeedsElevation(
            "in development, run `npm run tauri dev` from an administrator terminal instead".into(),
        ));
    }
    platform::relaunch_elevated()?;
    app.exit(0);
    Ok(())
}
