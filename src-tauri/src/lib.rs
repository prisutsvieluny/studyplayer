mod ai;
mod asr;
mod course;
mod settings;
mod store;
mod update;

use std::time::Duration;
use tauri::{Emitter, Manager, WindowEvent};

/// Called by the page after it has flushed its state on window close.
#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            Ok(())
        })
        .manage(asr::AsrState::default())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Let the page save progress first. Force exit after a short
                // timeout so a broken page can never block closing the app.
                api.prevent_close();
                let _ = window.emit("save-now", ());
                let app = window.app_handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(2500));
                    app.exit(0);
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            quit_app,
            store::load_store,
            store::save_store,
            course::scan_course,
            course::file_info,
            course::find_transcript,
            course::read_text_file,
            asr::transcribe,
            asr::asr_cancel,
            settings::get_settings,
            settings::set_settings,
            settings::set_api_key,
            settings::has_api_key,
            settings::delete_api_key,
            ai::ai_json,
            update::check_update,
            update::install_update,
        ])
        .run(tauri::generate_context!())
        .expect("StudyPlayer failed to start");
}
