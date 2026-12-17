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
        .manage(agents::AgentState::default())
        .invoke_handler(tauri::generate_handler![
            project::create_project,
            project::open_project,
            project::save_project,
            project::read_motion_files,
            project::write_motion_file,
            media::import_media,
            media::extract_reference_video,
            export::export_video,
            agents::detect_ai_providers,
            agents::pty_spawn,
            agents::pty_write,
            agents::pty_resize,
            agents::pty_kill,
            agents::agent_send_prompt,
            agents::agent_stop,
            tts::tts_synthesize,
            tts::tts_get_quota,
            tts::tts_save_api_key,
            tts::tts_get_api_key_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CutCode Studio");
}
