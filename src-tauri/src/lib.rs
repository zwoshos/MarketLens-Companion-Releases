mod addon_branding;
pub mod commands;
mod companion_release;
pub mod forever;
mod forever_lua;
mod market_v2;
pub mod constants;
pub mod installer;
pub mod model;
pub mod network;
pub mod security;
pub mod settings;
pub mod tray;
pub mod updater;
pub mod wow;

use tauri::Manager;
use tauri_plugin_autostart::MacosLauncher;

pub fn run() {
    tauri::Builder::default()
        // Register first: a second launch only focuses the existing tray instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .manage(updater::SharedState::default())
        .manage(tray::TrayUiState::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::open_project_website,
            companion_release::check_companion_update,
            companion_release::open_companion_downloads,
            forever::get_forever_settings,
            forever::normalize_forever_path,
            forever::detect_forever_paths,
            forever::save_forever_settings,
            forever::fetch_forever_catalog,
            forever::update_forever,
            forever::open_forever_data_folder,
            commands::save_settings,
            commands::detect_wow_paths,
            commands::normalize_wow_path,
            commands::detect_saved_realms,
            commands::fetch_catalog,
            commands::update_now,
            commands::open_data_folder,
        ])
        .setup(|app| {
            let current = settings::load(app.handle()).unwrap_or_default();
            tray::setup(app, &current)?;

            let hidden_argument = std::env::args().any(|argument| argument == "--hidden");
            let should_hide = hidden_argument && current.launch_minimized;
            if !should_hide {
                tray::show_main_window(app.handle());
            }

            updater::start_background_loop(app.handle().clone());
            forever::start_background_loop(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running MarketLens Companion");
}
