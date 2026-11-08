// Global UI state shared across components (Svelte 5 runes module).
import type { Book } from "./api";

export type Section = "feeds" | "library" | "settings";
export type Theme = "system" | "light" | "dark" | "sepia";

export const nav = $state({
  section: "feeds" as Section,
  /** When set, App.svelte shows <ReaderHost book={nav.openBook}/> full-screen over everything. */
  openBook: null as Book | null,
  /** Mobile: whether the slide-out navigation drawer is open. */
  drawerOpen: false,
  theme: (localStorage.getItem("theme") as Theme) || "system",
});

export function applyTheme() {
  localStorage.setItem("theme", nav.theme);
  const dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const t = nav.theme === "system" ? (dark ? "dark" : "light") : nav.theme;
  document.documentElement.dataset.theme = t;
}

/** Bumped whenever data changes after a sync, so views can reload. */
export const dataVersion = $state({ n: 0 });
