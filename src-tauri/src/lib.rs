mod clean;
mod commands;
mod error;
mod memory;
mod platform;
mod progress;
mod scan;
mod state;
mod walk;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state::AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::list_drives,
            commands::start_tree_scan,
            commands::cancel_job,
            commands::release_tree,
            commands::tree_list,
            commands::tree_search,
            commands::tree_extensions,
            commands::clean_rules,
            commands::start_clean_scan,
            commands::run_clean,
            commands::memory_status,
            commands::clear_memory,
            commands::relaunch_as_admin,
        ])
        .run(tauri::generate_context!())
        .expect("error while running application");
}
