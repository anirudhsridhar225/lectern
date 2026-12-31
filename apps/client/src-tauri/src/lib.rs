mod db;
mod error;
mod feeds;
mod library;
pub mod p2p;
mod scope;
mod secrets;
mod state;
mod sync;

use std::sync::{Arc, Mutex};

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init());
    // QR codes for pairing (Settings → Devices → Join a device → Scan the QR code).
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    // Device secrets sealed by the Android Keystore (see secrets.rs).
    #[cfg(target_os = "android")]
    let builder = builder.plugin(secrets::keystore::init());
    builder
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let books_dir = data_dir.join("books");
            std::fs::create_dir_all(&books_dir)?;
            let conn = db::open(&data_dir.join("lectern.db"))?;
            let device_id = db::device_id(&conn)?;
            secrets::forget_account(&conn);
            let http = reqwest::Client::builder()
                .user_agent(concat!("Lectern/", env!("CARGO_PKG_VERSION"), " (+RSS reader)"))
                .timeout(std::time::Duration::from_secs(60))
                .build()?;
            app.manage(state::AppState {
                db: Arc::new(Mutex::new(conn)),
                device_id,
                books_dir,
                http,
                p2p: Default::default(),
            });
            tauri::async_runtime::spawn(p2p::commands::start_if_paired(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            feeds::list_feeds,
            feeds::feed_counts,
            feeds::list_articles,
            feeds::get_article,
            feeds::set_article_state,
            feeds::mark_all_read,
            feeds::add_feed,
            feeds::update_feed,
            feeds::rename_folder,
            feeds::remove_feed,
            feeds::refresh_feeds,
            feeds::import_opml,
            feeds::export_opml,
            library::list_books,
            library::import_book,
            library::book_file,
            library::update_book_meta,
            library::update_book_progress,
            library::delete_book,
            library::remove_download,
            secrets::secret_store_status,
            scope::get_sync_settings,
            scope::set_sync_category,
            scope::set_default_scope,
            scope::set_scope,
            scope::set_download_policy,
            p2p::commands::p2p_status,
            p2p::commands::p2p_create_invite,
            p2p::commands::p2p_pair,
            p2p::commands::p2p_sync_now,
            p2p::commands::p2p_revoke,
            p2p::commands::p2p_set_device_name,
            p2p::commands::p2p_set_pairing_open,
            p2p::commands::p2p_nearby,
            p2p::commands::p2p_pair_nearby,
            p2p::commands::p2p_pair_decide,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lectern");
}
