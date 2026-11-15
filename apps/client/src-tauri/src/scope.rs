//! Selective sync: what stays on this device and what syncs.
//!
//! Two levels, both per device and never sent to other devices:
//! - **Categories**: record kinds this device sends *and* accepts (`USER_KINDS`).
//! - **Items**: `scope` on a feed or book. `local` means "Keep on this device only".
//!   Children follow their parent. Copies already on other devices are left as they are
//!   (frozen); Lectern never deletes them remotely.
use std::collections::BTreeSet;

use lectern_proto::*;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::{
    db::{meta_get, meta_set},
    error::Result,
    state::AppState,
};

pub const SYNCED: &str = "synced";
pub const LOCAL: &str = "local";

const DISABLED_KEY: &str = "sync_disabled_kinds";
const DOWNLOAD_KEY: &str = "download_policy";

/// Book files: fetch every synced book as soon as its record arrives.
pub const DOWNLOAD_AUTO: &str = "auto";
/// Fetch a book's file the first time it's opened (default on mobile).
pub const DOWNLOAD_ON_OPEN: &str = "on_open";
/// Metadata and progress only; files never come to this device.
pub const DOWNLOAD_NEVER: &str = "never";

pub fn download_policy(db: &Connection) -> rusqlite::Result<&'static str> {
    Ok(match meta_get(db, DOWNLOAD_KEY)?.as_deref() {
        Some(DOWNLOAD_AUTO) => DOWNLOAD_AUTO,
        Some(DOWNLOAD_ON_OPEN) => DOWNLOAD_ON_OPEN,
        Some(DOWNLOAD_NEVER) => DOWNLOAD_NEVER,
        // Syncing is something the user does on purpose, on the same network: bring the
        // files along so the book is there afterwards, also on phones.
        _ => DOWNLOAD_AUTO,
    })
}
const DEFAULT_SCOPE_KEY: &str = "sync_default_scope";

/// Record kinds this device has switched off.
pub fn disabled_kinds(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    Ok(meta_get(db, DISABLED_KEY)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

/// Kinds this device sends and accepts. `peer` is always included.
pub fn enabled_kinds(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let off = disabled_kinds(db)?;
    let mut kinds: Vec<String> = USER_KINDS.iter().filter(|k| !off.contains(**k)).map(|k| k.to_string()).collect();
    kinds.push(KIND_PEER.into());
    Ok(kinds)
}

fn check_kind(kind: &str) -> anyhow::Result<()> {
    anyhow::ensure!(USER_KINDS.contains(&kind), "unknown sync category: {kind}");
    Ok(())
}

/// Switch a category on or off for this device.
///
/// Turning one back on re-pulls from scratch (every peer cursor, and the server cursor,
/// go back to 0; LWW makes re-applying harmless) and re-logs every local record of that
/// kind, so peers that skipped them while it was off get them now.
pub fn set_kind_enabled(db: &Connection, kind: &str, enabled: bool) -> anyhow::Result<()> {
    check_kind(kind)?;
    let mut off = disabled_kinds(db)?;
    let changed = if enabled { off.remove(kind) } else { off.insert(kind.to_string()) };
    if !changed {
        return Ok(());
    }
    meta_set(db, DISABLED_KEY, &serde_json::to_string(&off)?)?;
    if enabled {
        let select = match kind {
            KIND_FEED => "SELECT id FROM feeds",
            KIND_ARTICLE_STATE => "SELECT id FROM article_state",
            KIND_BOOK => "SELECT id FROM books WHERE updated_at > 0",
            _ => "SELECT id FROM books WHERE p_updated_at > 0",
        };
        db.execute("DELETE FROM changelog WHERE kind=?1", [kind])?;
        db.execute(&format!("INSERT INTO changelog(kind, id) SELECT ?1, id FROM ({select})"), [kind])?;
        db.execute("UPDATE peer_state SET cursor=0", [])?;
        meta_set(db, "sync_cursor", "0")?;
    }
    Ok(())
}

pub fn default_scope(db: &Connection) -> rusqlite::Result<&'static str> {
    Ok(match meta_get(db, DEFAULT_SCOPE_KEY)?.as_deref() {
        Some(LOCAL) => LOCAL,
        _ => SYNCED,
    })
}

fn check_scope(scope: &str) -> anyhow::Result<()> {
    anyhow::ensure!(scope == SYNCED || scope == LOCAL, "scope must be 'synced' or 'local'");
    Ok(())
}

/// Set "Keep on this device only" (`local`) or `synced` on a feed or book.
///
/// local → synced marks the item and its children dirty (server sync) and the changelog
/// triggers give them fresh seqs (P2P), so other devices receive them.
pub fn set_item_scope(db: &Connection, kind: &str, id: &str, scope: &str) -> anyhow::Result<()> {
    check_scope(scope)?;
    let synced = scope == SYNCED;
    let n = match kind {
        KIND_FEED => {
            let n = db.execute(
                "UPDATE feeds SET scope=?2, dirty=CASE WHEN ?3 THEN 1 ELSE dirty END WHERE id=?1",
                params![id, scope, synced],
            )?;
            if synced {
                db.execute("UPDATE article_state SET dirty=1 WHERE feed_id=?1", [id])?;
            }
            n
        }
        KIND_BOOK => db.execute(
            "UPDATE books SET scope=?2,
                dirty=CASE WHEN ?3 THEN 1 ELSE dirty END,
                p_dirty=CASE WHEN ?3 AND p_updated_at > 0 THEN 1 ELSE p_dirty END,
                uploaded=CASE WHEN ?3 THEN 0 ELSE uploaded END
             WHERE id=?1",
            params![id, scope, synced],
        )?,
        _ => anyhow::bail!("only feeds and books have a scope, not {kind}"),
    };
    anyhow::ensure!(n == 1, "no {kind} with id {id}");
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct SyncSettings {
    /// Every user category with its on/off state, in display order.
    pub categories: Vec<(String, bool)>,
    /// Scope given to newly added feeds and books.
    pub default_scope: String,
    /// "auto" | "on_open" | "never": when book files come to this device.
    pub download_policy: String,
}

#[tauri::command]
pub fn get_sync_settings(state: State<'_, AppState>) -> Result<SyncSettings> {
    let db = state.db();
    let off = disabled_kinds(&db)?;
    Ok(SyncSettings {
        categories: USER_KINDS.iter().map(|k| (k.to_string(), !off.contains(*k))).collect(),
        default_scope: default_scope(&db)?.into(),
        download_policy: download_policy(&db)?.into(),
    })
}

#[tauri::command]
pub async fn set_sync_category(state: State<'_, AppState>, kind: String, enabled: bool) -> Result<()> {
    // Don't reset cursors under a P2P round that would write them back afterwards.
    let node = state.p2p.lock().await.clone();
    let _guard = match &node {
        Some(n) => Some(n.sync_lock.lock().await),
        None => None,
    };
    // Takes effect at the next sync.
    set_kind_enabled(&state.db(), &kind, enabled)?;
    Ok(())
}

#[tauri::command]
pub fn set_default_scope(state: State<'_, AppState>, scope: String) -> Result<()> {
    check_scope(&scope)?;
    meta_set(&state.db(), DEFAULT_SCOPE_KEY, &scope)?;
    Ok(())
}

#[tauri::command]
pub fn set_download_policy(state: State<'_, AppState>, policy: String) -> Result<()> {
    let ok = [DOWNLOAD_AUTO, DOWNLOAD_ON_OPEN, DOWNLOAD_NEVER].contains(&policy.as_str());
    if !ok {
        return Err(anyhow::anyhow!("download policy must be auto, on_open or never").into());
    }
    meta_set(&state.db(), DOWNLOAD_KEY, &policy)?;
    Ok(())
}

#[tauri::command]
pub fn set_scope(state: State<'_, AppState>, kind: String, id: String, scope: String) -> Result<()> {
    set_item_scope(&state.db(), &kind, &id, &scope)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::temp_db;
    use crate::sync::{apply_for_test as apply, collect_for_test as collect};
    use serde_json::json;

    fn ids(db: &Connection) -> Vec<String> {
        let mut v: Vec<String> = collect(db).into_iter().map(|r| format!("{}:{}", r.kind, r.id)).collect();
        v.sort();
        v
    }

    fn seq(db: &Connection, kind: &str, id: &str) -> Option<i64> {
        use rusqlite::OptionalExtension;
        db.query_row("SELECT seq FROM changelog WHERE kind=?1 AND id=?2", [kind, id], |r| r.get(0)).optional().unwrap()
    }

    #[test]
    fn local_items_and_their_children_stay_out_of_server_sync() {
        let (db, _dir) = temp_db();
        db.execute_batch(
            "INSERT INTO feeds(id, url, updated_at, device_id) VALUES('f1','u',1,'me');
             INSERT INTO article_state(id, feed_id, read, updated_at, device_id) VALUES('a1','f1',1,1,'me');
             INSERT INTO books(id, kind, added_at, updated_at, device_id, p_updated_at, p_dirty) VALUES('b1','pdf',1,1,'me',2,1);",
        )
        .unwrap();
        set_item_scope(&db, KIND_FEED, "f1", LOCAL).unwrap();
        set_item_scope(&db, KIND_BOOK, "b1", LOCAL).unwrap();
        assert!(ids(&db).is_empty());

        db.execute_batch(
            "UPDATE feeds SET dirty=0; UPDATE article_state SET dirty=0; UPDATE books SET dirty=0, p_dirty=0;",
        )
        .unwrap();
        set_item_scope(&db, KIND_FEED, "f1", SYNCED).unwrap();
        set_item_scope(&db, KIND_BOOK, "b1", SYNCED).unwrap();
        assert_eq!(
            ids(&db),
            ["article_state:a1", "book:b1", "book_progress:b1", "feed:f1"],
            "re-shared items get pushed"
        );
        assert!(set_item_scope(&db, KIND_ARTICLE_STATE, "a1", LOCAL).is_err());
        assert!(set_item_scope(&db, KIND_FEED, "nope", LOCAL).is_err());
        assert!(set_item_scope(&db, KIND_FEED, "f1", "public").is_err());
    }

    #[test]
    fn local_items_ignore_incoming_versions() {
        let (db, dir) = temp_db();
        db.execute("INSERT INTO feeds(id, url, title, updated_at, device_id) VALUES('f1','u','mine',1,'me')", [])
            .unwrap();
        set_item_scope(&db, KIND_FEED, "f1", LOCAL).unwrap();
        let theirs = Record {
            kind: KIND_FEED.into(),
            id: "f1".into(),
            updated_at: 99,
            device_id: "them".into(),
            deleted: false,
            data: json!({"url": "u", "title": "theirs"}),
        };
        assert!(!apply(&db, &dir.0, &theirs));
        let title: String = db.query_row("SELECT title FROM feeds WHERE id='f1'", [], |r| r.get(0)).unwrap();
        assert_eq!(title, "mine");
    }

    #[test]
    fn disabled_category_is_neither_sent_nor_accepted_and_reenabling_catches_up() {
        let (db, dir) = temp_db();
        db.execute("INSERT INTO feeds(id, url, updated_at, device_id) VALUES('f1','u',1,'me')", []).unwrap();
        set_kind_enabled(&db, KIND_FEED, false).unwrap();
        assert!(ids(&db).is_empty());
        assert!(!enabled_kinds(&db).unwrap().contains(&KIND_FEED.to_string()));
        let remote = Record {
            kind: KIND_FEED.into(),
            id: "f2".into(),
            updated_at: 5,
            device_id: "them".into(),
            deleted: false,
            data: json!({"url": "u2"}),
        };
        assert!(!apply(&db, &dir.0, &remote));

        meta_set(&db, "sync_cursor", "42").unwrap();
        db.execute("INSERT INTO peer_state(node_id, cursor) VALUES('peer', 7)", []).unwrap();
        let before = seq(&db, KIND_FEED, "f1").unwrap();
        set_kind_enabled(&db, KIND_FEED, true).unwrap();
        assert_eq!(ids(&db), ["feed:f1"], "still dirty, so it pushes now");
        assert!(seq(&db, KIND_FEED, "f1").unwrap() > before, "re-logged for peers");
        assert_eq!(meta_get(&db, "sync_cursor").unwrap().as_deref(), Some("0"));
        let cursor: i64 = db.query_row("SELECT cursor FROM peer_state", [], |r| r.get(0)).unwrap();
        assert_eq!(cursor, 0);
        assert!(apply(&db, &dir.0, &remote));
        assert!(set_kind_enabled(&db, KIND_PEER, false).is_err(), "the device list always syncs");
    }

    #[test]
    fn changelog_only_moves_on_real_changes() {
        let (db, _dir) = temp_db();
        db.execute("INSERT INTO feeds(id, url, updated_at, device_id) VALUES('f1','u',1,'me')", []).unwrap();
        let s1 = seq(&db, KIND_FEED, "f1").unwrap();
        db.execute("UPDATE feeds SET last_fetched=123, dirty=0 WHERE id='f1'", []).unwrap();
        assert_eq!(seq(&db, KIND_FEED, "f1"), Some(s1), "fetch bookkeeping isn't a change");
        db.execute("UPDATE feeds SET title='t', updated_at=2 WHERE id='f1'", []).unwrap();
        assert!(seq(&db, KIND_FEED, "f1").unwrap() > s1);
        // A progress stub (progress arrived before its book) isn't logged as a book.
        db.execute(
            "INSERT INTO books(id, kind, added_at, updated_at, device_id, deleted, p_updated_at) VALUES('b','pdf',0,0,'',1,5)",
            [],
        )
        .unwrap();
        assert_eq!(seq(&db, KIND_BOOK, "b"), None);
        assert!(seq(&db, KIND_BOOK_PROGRESS, "b").is_some());
    }
}
