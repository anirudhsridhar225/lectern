use std::sync::OnceLock;

use futures::StreamExt;
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::{
    db::{now_ms, short_hash},
    error::Result,
    state::AppState,
};

const KEEP_PER_FEED: i64 = 400;

pub fn feed_id(url: &str) -> String {
    short_hash(&["feed", url.trim()])
}

pub fn article_id(feed_id: &str, guid: &str) -> String {
    short_hash(&["article", feed_id, guid])
}

#[derive(Serialize)]
pub struct Feed {
    id: String,
    url: String,
    title: String,
    site_url: String,
    folder: String,
    unread: i64,
    last_fetched: i64,
    last_error: Option<String>,
    /// "synced" or "local" (Keep on this device only).
    scope: String,
}

#[derive(Serialize)]
pub struct ArticleSummary {
    id: String,
    feed_id: String,
    feed_title: String,
    title: String,
    link: String,
    author: String,
    snippet: String,
    image: String,
    published: i64,
    read: bool,
    starred: bool,
}

#[derive(Serialize)]
pub struct Article {
    id: String,
    feed_id: String,
    feed_title: String,
    site_url: String,
    title: String,
    link: String,
    author: String,
    content: String,
    image: String,
    published: i64,
    read: bool,
    starred: bool,
}

#[derive(Deserialize, Default)]
pub struct ArticleQuery {
    feed_id: Option<String>,
    folder: Option<String>,
    unread_only: Option<bool>,
    starred_only: Option<bool>,
    search: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
pub struct Counts {
    all_unread: i64,
    starred: i64,
}

#[tauri::command]
pub fn list_feeds(state: State<'_, AppState>) -> Result<Vec<Feed>> {
    let db = state.db();
    let mut stmt = db.prepare(
        "SELECT f.id, f.url, f.title, f.site_url, f.folder, f.last_fetched, f.last_error,
           (SELECT COUNT(*) FROM articles a LEFT JOIN article_state s ON s.id=a.id
             WHERE a.feed_id=f.id AND COALESCE(s.read,0)=0),
           f.scope
         FROM feeds f WHERE f.deleted=0 ORDER BY f.folder COLLATE NOCASE, f.title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Feed {
            id: r.get(0)?,
            url: r.get(1)?,
            title: r.get(2)?,
            site_url: r.get(3)?,
            folder: r.get(4)?,
            last_fetched: r.get(5)?,
            last_error: r.get(6)?,
            unread: r.get(7)?,
            scope: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[tauri::command]
pub fn feed_counts(state: State<'_, AppState>) -> Result<Counts> {
    let db = state.db();
    let all_unread = db.query_row(
        "SELECT COUNT(*) FROM articles a JOIN feeds f ON f.id=a.feed_id AND f.deleted=0
         LEFT JOIN article_state s ON s.id=a.id WHERE COALESCE(s.read,0)=0",
        [],
        |r| r.get(0),
    )?;
    let starred =
        db.query_row("SELECT COUNT(*) FROM article_state s JOIN articles a ON a.id=s.id WHERE s.starred=1", [], |r| {
            r.get(0)
        })?;
    Ok(Counts { all_unread, starred })
}

fn snippet(html: &str) -> String {
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static WS: OnceLock<Regex> = OnceLock::new();
    let tags = TAGS.get_or_init(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    let ws = WS.get_or_init(|| Regex::new(r"\s+").unwrap());
    let text = tags.replace_all(html, " ");
    let text = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#8217;", "’")
        .replace("&#8230;", "…");
    let text = ws.replace_all(&text, " ");
    text.trim().chars().take(220).collect()
}

#[tauri::command]
pub fn list_articles(state: State<'_, AppState>, query: ArticleQuery) -> Result<Vec<ArticleSummary>> {
    let db = state.db();
    let mut sql = String::from(
        "SELECT a.id, a.feed_id, f.title, a.title, a.link, a.author,
                CASE WHEN a.summary<>'' THEN a.summary ELSE substr(a.content,1,2000) END,
                a.image, a.published, COALESCE(s.read,0), COALESCE(s.starred,0)
         FROM articles a JOIN feeds f ON f.id=a.feed_id AND f.deleted=0
         LEFT JOIN article_state s ON s.id=a.id WHERE 1=1",
    );
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![];
    if let Some(fid) = &query.feed_id {
        sql.push_str(" AND a.feed_id=?");
        args.push(Box::new(fid.clone()));
    }
    if let Some(folder) = &query.folder {
        sql.push_str(" AND f.folder=?");
        args.push(Box::new(folder.clone()));
    }
    if query.unread_only.unwrap_or(false) {
        sql.push_str(" AND COALESCE(s.read,0)=0");
    }
    if query.starred_only.unwrap_or(false) {
        sql.push_str(" AND COALESCE(s.starred,0)=1");
    }
    if let Some(q) = query.search.as_ref().filter(|q| !q.trim().is_empty()) {
        sql.push_str(" AND (a.title LIKE ? OR a.summary LIKE ? OR a.content LIKE ?)");
        let like = format!("%{}%", q.trim());
        args.push(Box::new(like.clone()));
        args.push(Box::new(like.clone()));
        args.push(Box::new(like));
    }
    sql.push_str(" ORDER BY a.published DESC LIMIT ? OFFSET ?");
    args.push(Box::new(query.limit.unwrap_or(60)));
    args.push(Box::new(query.offset.unwrap_or(0)));

    let mut stmt = db.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
        let raw: String = r.get(6)?;
        Ok(ArticleSummary {
            id: r.get(0)?,
            feed_id: r.get(1)?,
            feed_title: r.get(2)?,
            title: r.get(3)?,
            link: r.get(4)?,
            author: r.get(5)?,
            snippet: snippet(&raw),
            image: r.get(7)?,
            published: r.get(8)?,
            read: r.get(9)?,
            starred: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[tauri::command]
pub fn get_article(state: State<'_, AppState>, id: String) -> Result<Article> {
    let db = state.db();
    Ok(db.query_row(
        "SELECT a.id, a.feed_id, f.title, f.site_url, a.title, a.link, a.author,
                CASE WHEN length(a.content) >= length(a.summary) THEN a.content ELSE a.summary END,
                a.image, a.published, COALESCE(s.read,0), COALESCE(s.starred,0)
         FROM articles a JOIN feeds f ON f.id=a.feed_id LEFT JOIN article_state s ON s.id=a.id
         WHERE a.id=?1",
        [&id],
        |r| {
            Ok(Article {
                id: r.get(0)?,
                feed_id: r.get(1)?,
                feed_title: r.get(2)?,
                site_url: r.get(3)?,
                title: r.get(4)?,
                link: r.get(5)?,
                author: r.get(6)?,
                content: r.get(7)?,
                image: r.get(8)?,
                published: r.get(9)?,
                read: r.get(10)?,
                starred: r.get(11)?,
            })
        },
    )?)
}

fn write_state(
    db: &Connection,
    device: &str,
    id: &str,
    read: Option<bool>,
    starred: Option<bool>,
) -> rusqlite::Result<()> {
    let cur: Option<(bool, bool, String)> = db
        .query_row(
            "SELECT COALESCE(s.read,0), COALESCE(s.starred,0), a.feed_id FROM articles a
             LEFT JOIN article_state s ON s.id=a.id WHERE a.id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((cur_read, cur_star, feed_id)) = cur else { return Ok(()) };
    let new_read = read.unwrap_or(cur_read);
    let new_star = starred.unwrap_or(cur_star);
    if new_read == cur_read && new_star == cur_star {
        return Ok(());
    }
    db.execute(
        "INSERT INTO article_state(id, feed_id, read, starred, updated_at, device_id, dirty)
         VALUES(?1,?2,?3,?4,?5,?6,1)
         ON CONFLICT(id) DO UPDATE SET read=?3, starred=?4, updated_at=?5, device_id=?6, dirty=1",
        params![id, feed_id, new_read, new_star, now_ms(), device],
    )?;
    Ok(())
}

#[tauri::command]
pub fn set_article_state(
    state: State<'_, AppState>,
    id: String,
    read: Option<bool>,
    starred: Option<bool>,
) -> Result<()> {
    let db = state.db();
    write_state(&db, &state.device_id, &id, read, starred)?;
    Ok(())
}

#[tauri::command]
pub fn mark_all_read(state: State<'_, AppState>, feed_id: Option<String>, folder: Option<String>) -> Result<usize> {
    let mut db = state.db();
    let tx = db.transaction()?;
    let ids: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT a.id FROM articles a JOIN feeds f ON f.id=a.feed_id AND f.deleted=0
             LEFT JOIN article_state s ON s.id=a.id
             WHERE COALESCE(s.read,0)=0 AND (?1 IS NULL OR a.feed_id=?1) AND (?2 IS NULL OR f.folder=?2)",
        )?;
        let rows = stmt.query_map(params![feed_id, folder], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for id in &ids {
        write_state(&tx, &state.device_id, id, Some(true), None)?;
    }
    tx.commit()?;
    Ok(ids.len())
}

// ---------- fetching ----------

struct ParsedEntry {
    guid: String,
    title: String,
    link: String,
    author: String,
    summary: String,
    content: String,
    image: String,
    published: i64,
}

struct ParsedFeed {
    title: String,
    site_url: String,
    entries: Vec<ParsedEntry>,
}

fn parse_feed(bytes: &[u8], feed_url: &str) -> anyhow::Result<ParsedFeed> {
    let feed = feed_rs::parser::Builder::new().base_uri(Some(feed_url)).build().parse(bytes)?;
    let now = now_ms();
    let site_url =
        feed.links.iter().find(|l| l.rel.as_deref() != Some("self")).map(|l| l.href.clone()).unwrap_or_default();
    let entries = feed
        .entries
        .into_iter()
        .map(|e| {
            let link = e
                .links
                .iter()
                .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
                .or(e.links.first())
                .map(|l| l.href.clone())
                .unwrap_or_default();
            let image = e
                .media
                .iter()
                .flat_map(|m| {
                    m.thumbnails.iter().map(|t| t.image.uri.clone()).chain(
                        m.content
                            .iter()
                            .filter(|c| c.content_type.as_ref().is_some_and(|t| t.to_string().starts_with("image/")))
                            .filter_map(|c| c.url.as_ref().map(|u| u.to_string())),
                    )
                })
                .next()
                .unwrap_or_default();
            ParsedEntry {
                guid: e.id,
                title: e.title.map(|t| t.content).unwrap_or_default(),
                link,
                author: e.authors.first().and_then(|a| a.name.clone()).unwrap_or_default(),
                summary: e.summary.map(|t| t.content).unwrap_or_default(),
                content: e.content.and_then(|c| c.body).unwrap_or_default(),
                image,
                published: e.published.or(e.updated).map(|d| d.timestamp_millis()).unwrap_or(now),
            }
        })
        .collect();
    Ok(ParsedFeed { title: feed.title.map(|t| t.content).unwrap_or_default(), site_url, entries })
}

/// Find `<link rel="alternate" type="application/rss+xml" href="...">` in HTML.
fn discover(html: &str, base: &str) -> Option<String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    static HREF: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| Regex::new(r#"(?is)<link\b[^>]*>"#).unwrap());
    let href = HREF.get_or_init(|| Regex::new(r#"(?is)href\s*=\s*["']([^"']+)["']"#).unwrap());
    let base = url::Url::parse(base).ok()?;
    for m in link.find_iter(html) {
        let tag = m.as_str().to_ascii_lowercase();
        if tag.contains("alternate")
            && (tag.contains("application/rss+xml")
                || tag.contains("application/atom+xml")
                || tag.contains("application/feed+json"))
        {
            if let Some(h) = href.captures(m.as_str()) {
                if let Ok(u) = base.join(&h[1]) {
                    return Some(u.to_string());
                }
            }
        }
    }
    None
}

async fn fetch(http: &reqwest::Client, url: &str) -> anyhow::Result<(String, Vec<u8>)> {
    let resp = http.get(url).send().await?.error_for_status()?;
    let final_url = resp.url().to_string();
    Ok((final_url, resp.bytes().await?.to_vec()))
}

fn normalize_url(input: &str) -> String {
    let t = input.trim();
    if t.contains("://") {
        t.to_string()
    } else {
        format!("https://{t}")
    }
}

fn store_entries(db: &mut Connection, feed_id: &str, entries: &[ParsedEntry]) -> rusqlite::Result<usize> {
    let tx = db.transaction()?;
    let now = now_ms();
    let mut new = 0;
    for e in entries {
        let id = article_id(feed_id, &e.guid);
        let n = tx.execute(
            "INSERT INTO articles(id, feed_id, guid, title, link, author, summary, content, image, published, fetched)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET title=?4, link=?5, author=?6, summary=?7, content=?8, image=?9
             WHERE title<>?4 OR summary<>?7 OR content<>?8",
            params![id, feed_id, e.guid, e.title, e.link, e.author, e.summary, e.content, e.image, e.published, now],
        )?;
        new += n;
    }
    // Retention: keep the newest N per feed, plus anything starred.
    tx.execute(
        "DELETE FROM articles WHERE feed_id=?1 AND id NOT IN (
            SELECT id FROM articles WHERE feed_id=?1 ORDER BY published DESC LIMIT ?2)
         AND id NOT IN (SELECT id FROM article_state WHERE starred=1)",
        params![feed_id, KEEP_PER_FEED],
    )?;
    tx.commit()?;
    Ok(new)
}

#[tauri::command]
pub async fn add_feed(state: State<'_, AppState>, url: String, folder: Option<String>) -> Result<String> {
    let mut url = normalize_url(&url);
    let (final_url, bytes) = fetch(&state.http, &url).await?;
    let parsed = match parse_feed(&bytes, &final_url) {
        Ok(p) => p,
        Err(_) => {
            let html = String::from_utf8_lossy(&bytes);
            let found =
                discover(&html, &final_url).ok_or_else(|| anyhow::anyhow!("No RSS/Atom feed found at {url}"))?;
            url = found;
            let (final_url, bytes) = fetch(&state.http, &url).await?;
            parse_feed(&bytes, &final_url)?
        }
    };
    let id = feed_id(&url);
    let title = if parsed.title.trim().is_empty() { url.clone() } else { parsed.title.clone() };
    let mut db = state.db();
    db.execute(
        "INSERT INTO feeds(id, url, title, site_url, folder, updated_at, device_id, deleted, dirty, last_fetched, scope)
         VALUES(?1,?2,?3,?4,?5,?6,?7,0,1,?6,?8)
         ON CONFLICT(id) DO UPDATE SET deleted=0, dirty=1, title=?3, site_url=?4, folder=?5, updated_at=?6, device_id=?7",
        params![
            id,
            url,
            title,
            parsed.site_url,
            folder.unwrap_or_default(),
            now_ms(),
            state.device_id,
            crate::scope::default_scope(&db)?
        ],
    )?;
    store_entries(&mut db, &id, &parsed.entries)?;
    Ok(id)
}

#[tauri::command]
pub fn update_feed(
    state: State<'_, AppState>,
    id: String,
    title: Option<String>,
    folder: Option<String>,
) -> Result<()> {
    let db = state.db();
    db.execute(
        "UPDATE feeds SET title=COALESCE(?2,title), folder=COALESCE(?3,folder), updated_at=?4, device_id=?5, dirty=1 WHERE id=?1",
        params![id, title, folder, now_ms(), state.device_id],
    )?;
    Ok(())
}

#[tauri::command]
pub fn rename_folder(state: State<'_, AppState>, old_name: String, new_name: String) -> Result<()> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err(anyhow::anyhow!("Folder name can't be empty").into());
    }
    if new_name == old_name {
        return Ok(());
    }
    let db = state.db();
    db.execute(
        "UPDATE feeds SET folder=?2, updated_at=?3, device_id=?4, dirty=1 WHERE folder=?1 AND deleted=0",
        params![old_name, new_name, now_ms(), state.device_id],
    )?;
    Ok(())
}

#[tauri::command]
pub fn remove_feed(state: State<'_, AppState>, id: String) -> Result<()> {
    let db = state.db();
    db.execute(
        "UPDATE feeds SET deleted=1, dirty=1, updated_at=?2, device_id=?3 WHERE id=?1",
        params![id, now_ms(), state.device_id],
    )?;
    db.execute("DELETE FROM articles WHERE feed_id=?1", [&id])?;
    Ok(())
}

#[derive(Serialize)]
pub struct RefreshResult {
    feeds: usize,
    new_articles: usize,
    errors: Vec<String>,
}

#[tauri::command]
pub async fn refresh_feeds(state: State<'_, AppState>, feed_id: Option<String>) -> Result<RefreshResult> {
    refresh(&state, feed_id, false).await
}

/// Fetch feeds (one, all, or only never-fetched ones) and store new articles.
pub async fn refresh(state: &AppState, feed_id: Option<String>, only_unfetched: bool) -> Result<RefreshResult> {
    let feeds: Vec<(String, String)> = {
        let db = state.db();
        let mut stmt = db.prepare(
            "SELECT id, url FROM feeds WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2=0 OR last_fetched=0)",
        )?;
        let rows = stmt.query_map(params![feed_id, only_unfetched], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let http = state.http.clone();
    let results: Vec<_> = futures::stream::iter(feeds.clone())
        .map(|(id, url)| {
            let http = http.clone();
            async move {
                let res = async {
                    let (final_url, bytes) = fetch(&http, &url).await?;
                    parse_feed(&bytes, &final_url)
                }
                .await;
                (id, url, res)
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;

    let mut db = state.db();
    let mut new_articles = 0;
    let mut errors = vec![];
    for (id, url, res) in results {
        match res {
            Ok(parsed) => {
                new_articles += store_entries(&mut db, &id, &parsed.entries)?;
                db.execute(
                    "UPDATE feeds SET last_fetched=?2, last_error=NULL,
                       site_url=CASE WHEN site_url='' THEN ?3 ELSE site_url END WHERE id=?1",
                    params![id, now_ms(), parsed.site_url],
                )?;
            }
            Err(e) => {
                let msg = format!("{e:#}");
                db.execute("UPDATE feeds SET last_error=?2 WHERE id=?1", params![id, msg])?;
                errors.push(format!("{url}: {msg}"));
            }
        }
    }
    Ok(RefreshResult { feeds: feeds.len(), new_articles, errors })
}

// ---------- OPML ----------

/// One `<outline xmlUrl=...>` from an OPML file.
#[derive(Debug, PartialEq)]
struct OpmlFeed {
    url: String,
    title: String,
    /// Title of the nearest enclosing folder outline ("" at top level).
    folder: String,
}

fn parse_opml(opml: &str) -> anyhow::Result<Vec<OpmlFeed>> {
    use quick_xml::{events::Event, XmlVersion};
    let mut reader = quick_xml::Reader::from_str(opml);
    let mut folders: Vec<Option<String>> = vec![];
    let mut found = vec![];
    loop {
        match reader.read_event()? {
            ev @ (Event::Start(_) | Event::Empty(_)) => {
                let (e, is_start) = match &ev {
                    Event::Start(e) => (e, true),
                    Event::Empty(e) => (e, false),
                    _ => unreachable!(),
                };
                if e.name().as_ref() != "outline" {
                    if is_start {
                        folders.push(None);
                    }
                    continue;
                }
                let mut xml_url = None;
                let mut title = String::new();
                for a in e.attributes().flatten() {
                    let v = a.normalized_value(XmlVersion::Implicit1_0).map(|v| v.to_string()).unwrap_or_default();
                    match a.key.as_ref() {
                        "xmlUrl" => xml_url = Some(v),
                        "title" => title = v,
                        "text" if title.is_empty() => title = v,
                        _ => {}
                    }
                }
                match xml_url {
                    Some(url) => {
                        let folder = folders.iter().rev().flatten().next().cloned().unwrap_or_default();
                        found.push(OpmlFeed { url, title, folder });
                        if is_start {
                            folders.push(None);
                        }
                    }
                    None if is_start => folders.push(Some(title)),
                    None => {}
                }
            }
            Event::End(_) => {
                folders.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(found)
}

#[tauri::command]
pub async fn import_opml(state: State<'_, AppState>, opml: String) -> Result<usize> {
    let found = parse_opml(&opml)?;
    let db = state.db();
    let now = now_ms();
    let scope = crate::scope::default_scope(&db)?;
    for OpmlFeed { url: u, title, folder } in &found {
        db.execute(
            "INSERT INTO feeds(id, url, title, folder, updated_at, device_id, deleted, dirty, scope)
             VALUES(?1,?2,?3,?4,?5,?6,0,1,?7)
             ON CONFLICT(id) DO UPDATE SET deleted=0, dirty=1, updated_at=?5, device_id=?6",
            params![feed_id(u), u, if title.is_empty() { u } else { title }, folder, now, state.device_id, scope],
        )?;
    }
    Ok(found.len())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[tauri::command]
pub fn export_opml(state: State<'_, AppState>) -> Result<String> {
    let db = state.db();
    let mut stmt = db.prepare("SELECT url, title, folder FROM feeds WHERE deleted=0 ORDER BY folder, title")?;
    let rows: Vec<(String, String, String)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n<head><title>Lectern subscriptions</title></head>\n<body>\n");
    let mut current: Option<&str> = None;
    for (url, title, folder) in &rows {
        if current != Some(folder.as_str()) {
            if current.is_some_and(|f| !f.is_empty()) {
                out.push_str("</outline>\n");
            }
            if !folder.is_empty() {
                out.push_str(&format!("<outline text=\"{0}\" title=\"{0}\">\n", xml_escape(folder)));
            }
            current = Some(folder);
        }
        out.push_str(&format!(
            "  <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"/>\n",
            xml_escape(title),
            xml_escape(url)
        ));
    }
    if current.is_some_and(|f| !f.is_empty()) {
        out.push_str("</outline>\n");
    }
    out.push_str("</body>\n</opml>\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::testutil::temp_db;

    fn feed(url: &str, title: &str, folder: &str) -> OpmlFeed {
        OpmlFeed { url: url.into(), title: title.into(), folder: folder.into() }
    }

    #[test]
    fn opml_nested_folders_and_title_fallback() {
        let opml = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>Subs</title></head>
  <body>
    <outline xmlUrl="https://top.example/feed" text="Top"/>
    <outline text="Tech" title="Tech">
      <outline type="rss" xmlUrl="https://a.example/rss" title="A title" text="A text"/>
      <outline text="Rust">
        <outline xmlUrl="https://b.example/atom" text="B"></outline>
      </outline>
      <outline xmlUrl="https://c.example/rss" text="C"/>
    </outline>
    <outline xmlUrl="https://d.example/rss"/>
  </body>
</opml>"#;
        assert_eq!(
            parse_opml(opml).unwrap(),
            vec![
                feed("https://top.example/feed", "Top", ""),
                feed("https://a.example/rss", "A title", "Tech"),
                feed("https://b.example/atom", "B", "Rust"),
                feed("https://c.example/rss", "C", "Tech"),
                feed("https://d.example/rss", "", ""),
            ]
        );
    }

    #[test]
    fn opml_unescapes_entities() {
        let opml = r#"<opml><body><outline text="Q&amp;A &lt;3 &#233;" xmlUrl="https://x.example/?a=1&amp;b=2"/></body></opml>"#;
        assert_eq!(parse_opml(opml).unwrap(), vec![feed("https://x.example/?a=1&b=2", "Q&A <3 é", "")]);
    }

    #[test]
    fn opml_normalizes_attribute_whitespace() {
        // XML attribute-value normalization (quick-xml >= 0.38): tab/newline become spaces.
        let opml = "<opml><body><outline text=\"A\tB\nC\" xmlUrl=\"https://w.example\"/></body></opml>";
        assert_eq!(parse_opml(opml).unwrap(), vec![feed("https://w.example", "A B C", "")]);
    }

    #[test]
    fn opml_rejects_malformed_xml() {
        assert!(parse_opml("<opml><body><outline text='x'></body></opml>").is_err());
    }

    #[test]
    fn opml_duplicate_attribute_keeps_first() {
        let opml =
            r#"<opml><body><outline xmlUrl="https://first.example" xmlUrl="https://second.example"/></body></opml>"#;
        assert_eq!(parse_opml(opml).unwrap(), vec![feed("https://first.example", "", "")]);
    }

    #[test]
    fn opml_many_duplicate_attributes_stays_fast() {
        // Guard against pathological attribute lists (cf. RUSTSEC-2026-0194).
        let attrs: String = (0..20_000).map(|i| format!(r#" a{}="x""#, i % 50)).collect();
        let opml = format!(r#"<opml><body><outline xmlUrl="https://x.example"{attrs}/></body></opml>"#);
        let t = std::time::Instant::now();
        assert_eq!(parse_opml(&opml).unwrap().len(), 1);
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t.elapsed());
    }

    const RSS: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>Example &amp; Co</title>
  <link>https://example.com/</link>
  <item>
    <title>First</title><link>https://example.com/1</link><guid>g1</guid>
    <description>&lt;p&gt;Hello&lt;/p&gt;</description>
    <pubDate>Tue, 10 Nov 2026 12:00:00 GMT</pubDate>
  </item>
  <item><title>Second</title><link>https://example.com/2</link><guid>g2</guid></item>
</channel></rss>"#;

    #[test]
    fn parses_rss() {
        let f = parse_feed(RSS.as_bytes(), "https://example.com/feed").unwrap();
        assert_eq!(f.title, "Example & Co");
        assert_eq!(f.site_url, "https://example.com/");
        assert_eq!(f.entries.len(), 2);
        let e = &f.entries[0];
        assert_eq!((e.guid.as_str(), e.title.as_str(), e.link.as_str()), ("g1", "First", "https://example.com/1"));
        assert_eq!(e.summary, "<p>Hello</p>");
        assert_eq!(e.published, 1_794_312_000_000);
    }

    #[test]
    fn parses_atom() {
        let atom = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Atom Example</title>
  <link rel="self" href="https://a.example/feed.xml"/>
  <link rel="alternate" href="https://a.example/"/>
  <id>urn:a</id><updated>2026-11-10T12:00:00Z</updated>
  <entry>
    <title type="html">A &amp;amp; B</title><id>urn:a:1</id>
    <link rel="alternate" href="https://a.example/1"/>
    <author><name>Ann</name></author>
    <updated>2026-11-10T12:00:00Z</updated>
    <content type="html">&lt;b&gt;hi&lt;/b&gt;</content>
  </entry>
</feed>"#;
        let f = parse_feed(atom.as_bytes(), "https://a.example/feed.xml").unwrap();
        assert_eq!(f.title, "Atom Example");
        assert_eq!(f.site_url, "https://a.example/");
        let e = &f.entries[0];
        assert_eq!((e.guid.as_str(), e.link.as_str(), e.author.as_str()), ("urn:a:1", "https://a.example/1", "Ann"));
        assert_eq!(e.content, "<b>hi</b>");
        assert_eq!(e.published, 1_794_312_000_000);
    }

    #[test]
    fn store_entries_counts_new_and_changed_only() {
        let (mut db, _dir) = temp_db();
        let entries = parse_feed(RSS.as_bytes(), "https://example.com/feed").unwrap().entries;
        assert_eq!(store_entries(&mut db, "f1", &entries).unwrap(), 2);
        assert_eq!(store_entries(&mut db, "f1", &entries).unwrap(), 0);
        let mut changed =
            parse_feed(RSS.replace("First", "First v2").as_bytes(), "https://example.com/feed").unwrap().entries;
        changed.truncate(1);
        assert_eq!(store_entries(&mut db, "f1", &changed).unwrap(), 1);
        let title: String =
            db.query_row("SELECT title FROM articles WHERE id=?1", [article_id("f1", "g1")], |r| r.get(0)).unwrap();
        assert_eq!(title, "First v2");
    }

    #[test]
    fn store_entries_retention_keeps_starred() {
        let (mut db, _dir) = temp_db();
        let entry = |i: i64| ParsedEntry {
            guid: format!("g{i}"),
            title: format!("t{i}"),
            link: String::new(),
            author: String::new(),
            summary: String::new(),
            content: String::new(),
            image: String::new(),
            published: i,
        };
        store_entries(&mut db, "f", &[entry(0)]).unwrap();
        write_state(&db, "dev", &article_id("f", "g0"), None, Some(true)).unwrap();
        let rest: Vec<_> = (1..=KEEP_PER_FEED + 5).map(entry).collect();
        store_entries(&mut db, "f", &rest).unwrap();
        let n: i64 = db.query_row("SELECT COUNT(*) FROM articles WHERE feed_id='f'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, KEEP_PER_FEED + 1, "newest N plus the starred oldest one");
        let starred_kept: bool =
            db.query_row("SELECT COUNT(*)=1 FROM articles WHERE id=?1", [article_id("f", "g0")], |r| r.get(0)).unwrap();
        assert!(starred_kept);
    }

    #[test]
    fn write_state_marks_dirty_and_skips_no_ops() {
        let (mut db, _dir) = temp_db();
        let entries = parse_feed(RSS.as_bytes(), "https://example.com/feed").unwrap().entries;
        store_entries(&mut db, "f1", &entries).unwrap();
        let id = article_id("f1", "g1");
        let state = |db: &Connection| -> Option<(bool, bool, bool, String)> {
            db.query_row("SELECT read, starred, dirty, feed_id FROM article_state WHERE id=?1", [&id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()
            .unwrap()
        };
        write_state(&db, "dev", &id, Some(false), None).unwrap();
        assert_eq!(state(&db), None, "unchanged state writes nothing");
        write_state(&db, "dev", &id, Some(true), None).unwrap();
        assert_eq!(state(&db), Some((true, false, true, "f1".into())));
        write_state(&db, "dev", &id, None, Some(true)).unwrap();
        assert_eq!(state(&db), Some((true, true, true, "f1".into())));
        write_state(&db, "dev", "no-such-article", Some(true), None).unwrap();
    }
}
