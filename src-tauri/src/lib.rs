mod commands;
mod compare;
mod engine;
mod excel;
mod pnp;
mod trust;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::wb_list_sheets,
            commands::wb_parse_bom,
            commands::bom_apply_mapping,
            commands::bom_compare,
            commands::pnp_parse_text,
            commands::pnp_audit,
            commands::save_excel,
            commands::open_url,
            commands::show_main_window,
            commands::set_ui_scale,
        ])
        .setup(|app| {
            // The window starts hidden (no white flash before the splash
            // paints). The frontend calls show_main_window on DOM ready; this
            // timer is a safety net in case the page never signals.
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(6));
                    if let Some(win) = handle.get_webview_window("main") {
                        commands::reveal_maximized(&win);
                    }
                });
            }

            trust::spawn_trust_check(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running BOM Tool");
}
