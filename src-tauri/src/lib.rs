pub mod agents;
pub mod export;
pub mod media;
pub mod models;
pub mod project;
pub mod tts;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(project::ProjectWatcherState::default())
        .invoke_handler(tauri::generate_handler![
            project::create_project,
            project::open_project,
            project::save_project,
            project::read_motion_files,
            project::write_motion_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CutCode Studio");
}
