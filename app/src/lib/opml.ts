// OPML import/export flows (file dialogs + plugin-fs).
import { open, save } from "@tauri-apps/plugin-dialog";
import { readTextFile, writeTextFile } from "@tauri-apps/plugin-fs";
import { api } from "./api";
import { loadFeeds, refresh } from "./feeds.svelte";
import { scheduleSync } from "./sync";
import { toast } from "./ui.svelte";
import { errMsg } from "./util";

export async function importOpmlFlow() {
  try {
    const path = await open({
      multiple: false,
      directory: false,
      title: "Import subscriptions",
      filters: [{ name: "OPML", extensions: ["opml", "xml"] }],
    });
    if (!path) return;
    const text = await readTextFile(path);
    const n = await api.importOpml(text);
    toast(n ? `Imported ${n} feed${n > 1 ? "s" : ""}` : "No new feeds found in that file", "success");
    await loadFeeds();
    scheduleSync();
    if (n) refresh(undefined, true);
  } catch (e) {
    toast(`Import failed: ${errMsg(e)}`, "error");
  }
}

export async function exportOpmlFlow() {
  try {
    const opml = await api.exportOpml();
    const path = await save({
      title: "Export subscriptions",
      defaultPath: "lectern-subscriptions.opml",
      filters: [{ name: "OPML", extensions: ["opml"] }],
    });
    if (!path) return;
    await writeTextFile(path, opml);
    toast("Subscriptions exported", "success");
  } catch (e) {
    toast(`Export failed: ${errMsg(e)}`, "error");
  }
}
