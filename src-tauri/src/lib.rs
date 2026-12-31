mod commands;
mod live;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(live::Engine::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.state::<live::Engine>().active()
            {
                api.prevent_close();
                if !window.state::<live::Engine>().connecting() {
                    let _ = tauri::Emitter::emit(window, "copy-active", ());
                }
            }
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_system_info,
            commands::ping_backend,
            live::setup_rclone,
            live::auth::connect_drive,
            live::auth::cancel_login,
            live::select_folder,
            live::list_entries,
            live::start_copy,
            live::clone::start_clone,
            live::copy_status,
            live::cancel_copy,
        ])
        .build(tauri::generate_context!())
        .expect("erro ao iniciar o RSend")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event
                && app.state::<live::Engine>().active()
            {
                api.prevent_exit();
                if !app.state::<live::Engine>().connecting() {
                    let _ = tauri::Emitter::emit(app, "copy-active", ());
                }
            }
        });
}
