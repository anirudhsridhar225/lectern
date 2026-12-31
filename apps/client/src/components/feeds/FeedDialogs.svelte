<script lang="ts">
  // Add-feed dialog, edit (rename / move) dialog and the feed context menu.
  // Mounted once in App; driven by `feedUI` in lib/feeds.svelte.ts.
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Dialog from "../common/Dialog.svelte";
  import ContextMenu, { type MenuItem } from "../common/ContextMenu.svelte";
  import Icon from "../common/Icon.svelte";
  import { api, type Feed } from "../../lib/api";
  import {
    feedUI, folderNames, addFeed, updateFeed, renameFolder, removeFeed, refresh, selectSource, loadFeeds,
    articles,
  } from "../../lib/feeds.svelte";
  import { importOpmlFlow } from "../../lib/opml";
  import { toast, confirmDialog } from "../../lib/ui.svelte";
  import { errMsg } from "../../lib/util";

  // ---- add ----
  let url = $state("");
  let folder = $state("");
  let adding = $state(false);
  let addError = $state("");

  $effect(() => {
    if (feedUI.addOpen) {
      url = "";
      folder = "";
      addError = "";
      adding = false;
    }
  });

  async function submitAdd(e?: Event) {
    e?.preventDefault();
    let u = url.trim();
    if (!u) return;
    if (!/^[a-z]+:\/\//i.test(u)) u = `https://${u}`;
    adding = true;
    addError = "";
    try {
      const id = await addFeed(u, folder.trim());
      feedUI.addOpen = false;
      selectSource({ kind: "feed", id });
      toast("Subscribed", "success");
      refresh(id, true);
    } catch (err) {
      addError = errMsg(err) || "Couldn't find a feed at that address.";
    } finally {
      adding = false;
    }
  }

  // ---- edit ----
  let title = $state("");
  let editFolder = $state("");
  let saving = $state(false);
  let titleEl: HTMLInputElement | undefined = $state();
  let folderEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    const ed = feedUI.edit;
    if (!ed) return;
    title = ed.feed.title;
    editFolder = ed.feed.folder;
    saving = false;
    setTimeout(() => {
      const el = ed.focus === "folder" ? folderEl : titleEl;
      el?.focus();
      el?.select();
    }, 60);
  });

  async function submitEdit(e?: Event) {
    e?.preventDefault();
    const ed = feedUI.edit;
    if (!ed) return;
    saving = true;
    try {
      await updateFeed(ed.feed, title.trim() || ed.feed.title, editFolder.trim());
      feedUI.edit = null;
    } catch (err) {
      toast(`Couldn't save: ${errMsg(err)}`, "error");
    } finally {
      saving = false;
    }
  }

  // ---- rename folder ----
  let folderName = $state("");
  let folderSaving = $state(false);
  let folderNameEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    const rf = feedUI.renameFolder;
    if (!rf) return;
    folderName = rf.name;
    folderSaving = false;
    setTimeout(() => {
      folderNameEl?.focus();
      folderNameEl?.select();
    }, 60);
  });

  async function submitFolderRename(e?: Event) {
    e?.preventDefault();
    const rf = feedUI.renameFolder;
    if (!rf) return;
    const next = folderName.trim();
    if (!next) return;
    folderSaving = true;
    try {
      await renameFolder(rf.name, next);
      feedUI.renameFolder = null;
    } catch (err) {
      toast(`Couldn't rename folder: ${errMsg(err)}`, "error");
    } finally {
      folderSaving = false;
    }
  }

  // ---- context menu ----
  async function keepFeedLocal(f: Feed) {
    const ok = await confirmDialog({
      title: `Keep “${f.title}” on this device only?`,
      message:
        "It stops syncing from now on, along with what you've read and starred in it. Your other devices keep their copy but won't get updates.",
      confirmLabel: "Keep on this device",
    });
    if (ok) await setFeedScope(f, "local");
  }

  async function setFeedScope(f: Feed, scope: Feed["scope"]) {
    try {
      await api.setScope("feed", f.id, scope);
      await loadFeeds();
      toast(scope === "local" ? `${f.title} is kept on this device only` : `${f.title} syncs to your devices`, "success");
    } catch (err) {
      toast(`Couldn't change that: ${errMsg(err)}`, "error");
    }
  }

  async function unsubscribe(f: Feed) {
    const ok = await confirmDialog({
      title: `Unsubscribe from “${f.title}”?`,
      message: "Its articles will be removed from this device. Starred articles from this feed will be lost too.",
      confirmLabel: "Unsubscribe",
      danger: true,
    });
    if (!ok) return;
    try {
      await removeFeed(f);
      toast(`Unsubscribed from ${f.title}`, "success");
    } catch (err) {
      toast(`Couldn't unsubscribe: ${errMsg(err)}`, "error");
    }
  }

  async function markFeedRead(f: Feed) {
    try {
      const n = await api.markAllRead(f.id);
      await loadFeeds();
      articles.version++;
      toast(n ? `Marked ${n} as read` : "Nothing unread", "success");
    } catch (err) {
      toast(errMsg(err), "error");
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast("Copied to clipboard", "success");
    } catch {
      toast("Couldn't access the clipboard", "error");
    }
  }

  const menuItems = $derived.by((): MenuItem[] => {
    const f = feedUI.menu?.feed;
    if (!f) return [];
    const items: MenuItem[] = [
      { label: "Refresh", icon: "refresh", run: () => refresh(f.id) },
      { label: "Mark all as read", icon: "check-all", run: () => markFeedRead(f) },
      { label: "Rename…", icon: "edit", run: () => (feedUI.edit = { feed: f, focus: "title" }) },
      { label: "Move to folder…", icon: "folder-input", run: () => (feedUI.edit = { feed: f, focus: "folder" }) },
      { label: "Copy feed URL", icon: "copy", run: () => copy(f.url) },
    ];
    if (f.site_url) items.push({ label: "Open website", icon: "external", run: () => openUrl(f.site_url).catch(() => window.open(f.site_url, "_blank")) });
    items.push(
      f.scope === "local"
        ? { label: "Sync to my devices", icon: "cloud", run: () => setFeedScope(f, "synced") }
        : { label: "Keep on this device only", icon: "device", run: () => keepFeedLocal(f) },
    );
    items.push({ label: "Unsubscribe", icon: "trash", danger: true, run: () => unsubscribe(f) });
    return items;
  });

  const folderMenuItems = $derived.by((): MenuItem[] => {
    const name = feedUI.folderMenu?.name;
    if (!name) return [];
    return [{ label: "Rename…", icon: "edit", run: () => (feedUI.renameFolder = { name }) }];
  });

  const folders = $derived(folderNames());
</script>

<datalist id="lectern-folders">
  {#each folders as f}<option value={f}></option>{/each}
</datalist>

<Dialog open={feedUI.addOpen} title="Add a feed" onclose={() => (feedUI.addOpen = false)}>
  <form class="form" onsubmit={submitAdd} id="add-feed-form">
    <label class="field">
      <span>Feed or website address</span>
      <input class="input" type="url" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false"
        placeholder="example.com or https://example.com/feed.xml" bind:value={url} disabled={adding} />
      <small>Paste a site address and Lectern will find its feed.</small>
    </label>
    <label class="field">
      <span>Folder <em>(optional)</em></span>
      <input class="input" list="lectern-folders" placeholder="e.g. Tech" bind:value={folder} disabled={adding} />
    </label>
    {#if addError}
      <div class="error"><Icon name="alert" size={16} /> <span>{addError}</span></div>
    {/if}
  </form>
  <button class="link" onclick={() => { feedUI.addOpen = false; importOpmlFlow(); }}>
    <Icon name="upload" size={15} /> Import subscriptions from OPML…
  </button>
  {#snippet actions()}
    <button class="btn" onclick={() => (feedUI.addOpen = false)}>Cancel</button>
    <button class="btn btn-primary" type="submit" form="add-feed-form" disabled={adding || !url.trim()}>
      {#if adding}<Icon name="refresh" size={16} class="spin" /> Finding feed…{:else}Subscribe{/if}
    </button>
  {/snippet}
</Dialog>

<Dialog open={!!feedUI.edit} title={feedUI.edit?.focus === "folder" ? "Move to folder" : "Edit feed"} onclose={() => (feedUI.edit = null)}>
  <form class="form" onsubmit={submitEdit} id="edit-feed-form">
    <label class="field">
      <span>Name</span>
      <input class="input" bind:this={titleEl} bind:value={title} disabled={saving} />
    </label>
    <label class="field">
      <span>Folder</span>
      <input class="input" bind:this={folderEl} list="lectern-folders" placeholder="No folder" bind:value={editFolder} disabled={saving} />
      {#if folders.length}
        <div class="chips">
          <button type="button" class="chip" class:on={!editFolder.trim()} onclick={() => (editFolder = "")}>None</button>
          {#each folders as f}
            <button type="button" class="chip" class:on={editFolder.trim() === f} onclick={() => (editFolder = f)}>{f}</button>
          {/each}
        </div>
      {/if}
    </label>
  </form>
  {#snippet actions()}
    <button class="btn" onclick={() => (feedUI.edit = null)}>Cancel</button>
    <button class="btn btn-primary" type="submit" form="edit-feed-form" disabled={saving}>Save</button>
  {/snippet}
</Dialog>

<Dialog open={!!feedUI.renameFolder} title="Rename folder" onclose={() => (feedUI.renameFolder = null)}>
  <form class="form" onsubmit={submitFolderRename} id="rename-folder-form">
    <label class="field">
      <span>Name</span>
      <input class="input" bind:this={folderNameEl} bind:value={folderName} disabled={folderSaving} />
    </label>
  </form>
  {#snippet actions()}
    <button class="btn" onclick={() => (feedUI.renameFolder = null)}>Cancel</button>
    <button class="btn btn-primary" type="submit" form="rename-folder-form" disabled={folderSaving || !folderName.trim()}>Save</button>
  {/snippet}
</Dialog>

{#if feedUI.menu}
  <ContextMenu items={menuItems} x={feedUI.menu.x} y={feedUI.menu.y} title={feedUI.menu.feed.title} onclose={() => (feedUI.menu = null)} />
{/if}
{#if feedUI.folderMenu}
  <ContextMenu items={folderMenuItems} x={feedUI.folderMenu.x} y={feedUI.folderMenu.y} title={feedUI.folderMenu.name} onclose={() => (feedUI.folderMenu = null)} />
{/if}

<style>
  .form { display: flex; flex-direction: column; gap: 14px; }
  em { font-style: normal; color: var(--fg-faint); font-weight: 400; }
  .error {
    display: flex; gap: 8px; align-items: flex-start; padding: 10px 12px; border-radius: var(--radius-m);
    background: var(--danger-soft); color: var(--danger); font-size: 13.5px; line-height: 1.4; user-select: text;
  }
  .error :global(.icon) { margin-top: 1px; }
  .link { display: inline-flex; align-items: center; gap: 6px; align-self: flex-start; color: var(--fg-muted); font-size: 13px; padding: 4px 0; }
  .link:hover { color: var(--fg); }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 4px; }
  .chip {
    padding: 4px 10px; border-radius: var(--radius-s); font-size: 13px; border: 1px solid var(--border); color: var(--fg-muted);
    transition: background .12s, color .12s, border-color .12s;
  }
  .chip:hover { background: var(--bg-hover); color: var(--fg); }
  .chip.on { background: var(--accent-soft); border-color: var(--accent); color: var(--accent); font-weight: 550; }
  @media (pointer: coarse) { .chip { padding: 8px 14px; } }
</style>
