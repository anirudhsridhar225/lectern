// RSS state shared by the sidebar (App), the article list and the article view.
import { api, type ArticleSummary, type Feed } from "./api";
import { nav } from "./nav.svelte";
import { toast } from "./ui.svelte";
import { errMsg } from "./util";

export type Filter = "unread" | "all" | "starred";
export type Source =
  | { kind: "all" }
  | { kind: "feed"; id: string }
  | { kind: "folder"; name: string };

export const PAGE = 60;

export const feeds = $state({
  list: [] as Feed[],
  allUnread: 0,
  starred: 0,
  loaded: false,
  refreshing: false,
});

export const view = $state({
  source: { kind: "all" } as Source,
  filter: ((localStorage.getItem("feeds.filter") as Filter) || "unread") as Filter,
  search: "",
  /** Article currently open in the reading pane / pushed view. */
  selectedId: null as string | null,
});

export const articles = $state({
  items: [] as ArticleSummary[],
  loading: false,
  done: false,
  error: "",
  /** Bump to force the article list to reload (e.g. after a refresh). */
  version: 0,
});

/** Dialog / menu requests, rendered by <FeedDialogs/> (mounted once in App). */
export const feedUI = $state({
  addOpen: false,
  edit: null as { feed: Feed; focus: "title" | "folder" } | null,
  menu: null as { feed: Feed; x: number; y: number } | null,
  folderMenu: null as { name: string; x: number; y: number } | null,
  renameFolder: null as { name: string } | null,
});

/** Which folders the sidebar has collapsed (kept across restarts). */
export const collapsedFolders = $state<Record<string, boolean>>(
  JSON.parse(localStorage.getItem("feeds.collapsed") || "{}"),
);

export function toggleFolder(name: string) {
  collapsedFolders[name] = !collapsedFolders[name];
  localStorage.setItem("feeds.collapsed", JSON.stringify(collapsedFolders));
}

// ---------- feeds ----------

export async function loadFeeds() {
  try {
    const [list, counts] = await Promise.all([api.listFeeds(), api.feedCounts()]);
    feeds.list = list;
    feeds.allUnread = counts.all_unread;
    feeds.starred = counts.starred;
  } catch (e) {
    toast(`Couldn't load feeds: ${errMsg(e)}`, "error");
  } finally {
    feeds.loaded = true;
  }
}

export function feedById(id: string): Feed | undefined {
  return feeds.list.find((f) => f.id === id);
}

export interface FolderGroup {
  name: string; // "" = feeds without folder
  feeds: Feed[];
  unread: number;
}

export function groupFeeds(list: Feed[]): FolderGroup[] {
  const map = new Map<string, Feed[]>();
  for (const f of list) {
    const k = f.folder || "";
    if (!map.has(k)) map.set(k, []);
    map.get(k)!.push(f);
  }
  const byTitle = (a: Feed, b: Feed) => a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
  const groups = [...map.entries()].map(([name, fs]) => ({
    name,
    feeds: fs.sort(byTitle),
    unread: fs.reduce((n, f) => n + f.unread, 0),
  }));
  // Folders first (alphabetical), loose feeds last.
  return groups.sort((a, b) => {
    if (!a.name) return 1;
    if (!b.name) return -1;
    return a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
  });
}

export function folderNames(): string[] {
  return [...new Set(feeds.list.map((f) => f.folder).filter(Boolean))].sort();
}

export function sourceTitle(s: Source = view.source): string {
  if (s.kind === "feed") return feedById(s.id)?.title || "Feed";
  if (s.kind === "folder") return s.name;
  return view.filter === "starred" ? "Starred" : view.filter === "unread" ? "Unread" : "All Articles";
}

export function selectSource(source: Source, filter?: Filter) {
  view.source = source;
  if (filter) setFilter(filter);
  view.selectedId = null;
  nav.section = "feeds";
  nav.drawerOpen = false;
}

export function setFilter(f: Filter) {
  view.filter = f;
  localStorage.setItem("feeds.filter", f);
}

export async function refresh(feedId?: string, quiet = false) {
  if (feeds.refreshing) return;
  feeds.refreshing = true;
  try {
    const r = await api.refreshFeeds(feedId);
    await loadFeeds();
    articles.version++;
    if (!quiet) {
      if (r.errors.length)
        toast(`${r.errors.length} feed${r.errors.length > 1 ? "s" : ""} failed to update`, "error");
      else toast(r.new_articles ? `${r.new_articles} new article${r.new_articles > 1 ? "s" : ""}` : "You're up to date", "success");
    }
  } catch (e) {
    if (!quiet) toast(`Refresh failed: ${errMsg(e)}`, "error");
  } finally {
    feeds.refreshing = false;
  }
}

export async function addFeed(url: string, folder?: string) {
  const id = await api.addFeed(url, folder || undefined);
  await loadFeeds();
  return id;
}

export async function updateFeed(feed: Feed, title: string, folder: string) {
  await api.updateFeed(feed.id, title, folder);
  await loadFeeds();
}

export async function renameFolder(oldName: string, newName: string) {
  await api.renameFolder(oldName, newName);
  // Keep the renamed folder selected, and its collapsed state.
  if (view.source.kind === "folder" && view.source.name === oldName) {
    view.source = { kind: "folder", name: newName };
  }
  if (oldName in collapsedFolders) {
    collapsedFolders[newName] = collapsedFolders[oldName];
    delete collapsedFolders[oldName];
    localStorage.setItem("feeds.collapsed", JSON.stringify(collapsedFolders));
  }
  await loadFeeds();
}

export async function removeFeed(feed: Feed) {
  await api.removeFeed(feed.id);
  if (view.source.kind === "feed" && view.source.id === feed.id) selectSource({ kind: "all" });
  await loadFeeds();
  articles.version++;
}

// ---------- articles ----------

let reqToken = 0;
/** Ids that became read while viewing the Unread filter (they shift server offsets). */
const readSinceLoad = new Set<string>();

function query(offset: number) {
  const s = view.source;
  return {
    feed_id: s.kind === "feed" ? s.id : undefined,
    folder: s.kind === "folder" ? s.name : undefined,
    unread_only: view.filter === "unread" || undefined,
    starred_only: view.filter === "starred" || undefined,
    search: view.search.trim() || undefined,
    limit: PAGE,
    offset,
  };
}

export async function loadArticles(reset: boolean) {
  if (!reset && (articles.loading || articles.done)) return;
  const token = ++reqToken;
  if (reset) {
    readSinceLoad.clear();
    articles.done = false;
    articles.error = "";
  }
  articles.loading = true;
  const offset = reset ? 0 : articles.items.length - readSinceLoad.size;
  try {
    const page = await api.listArticles(query(offset));
    if (token !== reqToken) return;
    if (reset) articles.items = page;
    else {
      const seen = new Set(articles.items.map((a) => a.id));
      articles.items.push(...page.filter((a) => !seen.has(a.id)));
    }
    articles.done = page.length < PAGE;
  } catch (e) {
    if (token !== reqToken) return;
    articles.error = errMsg(e);
    if (reset) articles.items = [];
  } finally {
    if (token === reqToken) articles.loading = false;
  }
}

function adjustUnread(feedId: string, delta: number) {
  const f = feedById(feedId);
  if (f) f.unread = Math.max(0, f.unread + delta);
  feeds.allUnread = Math.max(0, feeds.allUnread + delta);
}

/** Set read state of an article (list item and counts updated optimistically). */
export async function setRead(id: string, feedId: string, read: boolean, wasRead?: boolean) {
  const item = articles.items.find((a) => a.id === id);
  const prev = item ? item.read : wasRead;
  if (prev === read) return;
  if (item) item.read = read;
  if (prev !== undefined) adjustUnread(feedId, read ? -1 : 1);
  if (view.filter === "unread") read ? readSinceLoad.add(id) : readSinceLoad.delete(id);
  try {
    await api.setArticleState(id, { read });
  } catch (e) {
    if (item) item.read = !read;
    if (prev !== undefined) adjustUnread(feedId, read ? 1 : -1);
    toast(`Couldn't update article: ${errMsg(e)}`, "error");
  }
}

export async function setStarred(id: string, starred: boolean) {
  const item = articles.items.find((a) => a.id === id);
  if (item) item.starred = starred;
  feeds.starred = Math.max(0, feeds.starred + (starred ? 1 : -1));
  try {
    await api.setArticleState(id, { starred });
  } catch (e) {
    if (item) item.starred = !starred;
    feeds.starred = Math.max(0, feeds.starred + (starred ? -1 : 1));
    toast(`Couldn't update article: ${errMsg(e)}`, "error");
  }
}

export async function markAllRead() {
  const s = view.source;
  try {
    const n = await api.markAllRead(
      s.kind === "feed" ? s.id : undefined,
      s.kind === "folder" ? s.name : undefined,
    );
    for (const a of articles.items) a.read = true;
    await loadFeeds();
    toast(n ? `Marked ${n} article${n > 1 ? "s" : ""} as read` : "Nothing unread here", "success");
  } catch (e) {
    toast(`Couldn't mark as read: ${errMsg(e)}`, "error");
  }
}

export function openArticle(a: ArticleSummary) {
  view.selectedId = a.id;
  if (!a.read) setRead(a.id, a.feed_id, true);
}

/** Move selection by `dir` (+1 next / -1 previous) in the list. */
export function step(dir: 1 | -1) {
  const items = articles.items;
  if (!items.length) return;
  const i = items.findIndex((a) => a.id === view.selectedId);
  const j = i < 0 ? (dir > 0 ? 0 : items.length - 1) : i + dir;
  if (j < 0 || j >= items.length) return;
  openArticle(items[j]);
  if (j >= items.length - 5) loadArticles(false);
}
