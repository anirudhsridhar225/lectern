// Colour mode and accent for the landing page. Both persist in localStorage
// (when it's available) and are mirrored onto <html> as data attributes, which
// app.css reads. index.html applies the stored values before first paint.

export type Mode = "system" | "light" | "dark";

// The app's seven accents. Each has a bright tone for dark surfaces and a
// deeper one for light surfaces, both chosen to clear WCAG AA against the
// text drawn on top of them (--accent-fg).
export const accents = [
  { id: "green", label: "Green", dark: "#1ed760", light: "#15803d" },
  { id: "orange", label: "Orange", dark: "#ff7a33", light: "#c2410c" },
  { id: "pink", label: "Pink", dark: "#ff6fb5", light: "#be185d" },
  { id: "blue", label: "Blue", dark: "#4da3ff", light: "#1d4ed8" },
  { id: "violet", label: "Violet", dark: "#a78bfa", light: "#6d28d9" },
  { id: "yellow", label: "Yellow", dark: "#ffd23f", light: "#a16207" },
  { id: "red", label: "Red", dark: "#ff5a5f", light: "#b91c1c" },
] as const;

export type Accent = (typeof accents)[number]["id"];

const MODE_KEY = "lectern-site-mode";
const ACCENT_KEY = "lectern-site-accent";

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Storage blocked (private window, disabled site data): the choice just won't persist.
  }
}

const storedMode = read(MODE_KEY);
const storedAccent = read(ACCENT_KEY);
const query = window.matchMedia("(prefers-color-scheme: light)");

export const prefs = $state({
  mode: (storedMode === "light" || storedMode === "dark" ? storedMode : "system") as Mode,
  accent: (accents.some((a) => a.id === storedAccent) ? storedAccent : "orange") as Accent,
  systemLight: query.matches,
});

query.addEventListener("change", (e) => {
  prefs.systemLight = e.matches;
});

export function isLight() {
  return prefs.mode === "light" || (prefs.mode === "system" && prefs.systemLight);
}

function apply() {
  const root = document.documentElement;
  if (prefs.mode === "system") delete root.dataset.theme;
  else root.dataset.theme = prefs.mode;
  root.dataset.accent = prefs.accent;
}

export function setMode(mode: Mode) {
  prefs.mode = mode;
  write(MODE_KEY, mode === "system" ? null : mode);
  apply();
}

export function setAccent(accent: Accent) {
  prefs.accent = accent;
  write(ACCENT_KEY, accent === "orange" ? null : accent);
  apply();
}

apply();
