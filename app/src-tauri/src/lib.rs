mod db;
mod error;
mod feeds;
mod library;
mod state;
mod sync;

use std::sync::Mutex;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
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
                db: Mutex::new(conn),
                device_id,
                books_dir,
                http,
                sync_lock: tokio::sync::Mutex::new(()),
            });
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
            sync::get_sync_config,
            sync::set_sync_config,
            sync::sync_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lectern");
}
