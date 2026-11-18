mod auth;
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
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_deep_link::init());
    // QR codes for pairing (Settings → Devices → Enter a pairing code → Scan).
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
            let http = reqwest::Client::builder()
                .user_agent(concat!("Lectern/", env!("CARGO_PKG_VERSION"), " (+RSS reader)"))
                .timeout(std::time::Duration::from_secs(60))
                .build()?;
            app.manage(state::AppState {
                db: Arc::new(Mutex::new(conn)),
                device_id,
                books_dir,
                http,
                sync_lock: tokio::sync::Mutex::new(()),
                auth: Default::default(),
                p2p: Default::default(),
            });
            tauri::async_runtime::spawn(p2p::commands::start_if_paired(app.handle().clone()));
            #[cfg(mobile)]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        auth::handle_deep_link(&handle, &url);
                    }
                });
            }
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
            sync::sync_now,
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
            p2p::commands::p2p_set_net,
            p2p::commands::p2p_set_pairing_open,
            p2p::commands::p2p_nearby,
            p2p::commands::p2p_pair_nearby,
            p2p::commands::p2p_pair_decide,
            auth::get_account,
            auth::set_server_url,
            auth::sign_in,
            auth::sign_out,
            auth::confirm_account_switch,
            auth::list_sessions,
            auth::revoke_session,
            auth::open_account_page,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lectern");
}
