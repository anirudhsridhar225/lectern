import type { Book } from "../../lib/api";

/** Stable 32-bit hash of a string (FNV-1a). */
export function hash(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

// Curated hue/saturation pairs so generated covers look like real cloth/paper bindings.
const PALETTE: [number, number, number][] = [
  [8, 48, 38], [24, 52, 40], [38, 46, 38], [96, 22, 32], [152, 28, 28], [174, 34, 28],
  [198, 40, 32], [214, 36, 36], [232, 30, 38], [262, 26, 36], [292, 22, 34], [336, 36, 38],
  [20, 12, 26], [210, 14, 24],
];

/** Colors for a generated cover, derived deterministically from the book id. */
export function coverColors(id: string) {
  const h0 = hash(id);
  const [h, s, l] = PALETTE[h0 % PALETTE.length];
  const variant = (h0 >>> 8) % 3;
  return {
    bg: `hsl(${h} ${s}% ${l}%)`,
    bg2: `hsl(${(h + 14) % 360} ${s + 6}% ${Math.max(14, l - 12)}%)`,
    fg: `hsl(${h} 30% 93%)`,
    rule: `hsl(${(h + 30) % 360} 55% 72%)`,
    variant,
  };
}

export function fileStem(fileName: string): string {
  const base = fileName.split(/[\\/]/).pop() ?? fileName;
  return base.replace(/\.(epub|pdf)$/i, "");
}

/** Human title from a file name: strip extension, underscores/dots -> spaces. */
export function titleFromFileName(fileName: string): string {
  return (
    fileStem(fileName)
      .replace(/[_]+/g, " ")
      .replace(/(?<=\w)\.(?=\w)/g, " ")
      .replace(/\s+/g, " ")
      .trim() || fileName
  );
}

export function displayTitle(b: Book): string {
  return b.title?.trim() || titleFromFileName(b.file_name || "Untitled");
}

export type ProgressState = "new" | "reading" | "finished";
export function progressState(b: Book): ProgressState {
  if (b.progress >= 0.995) return "finished";
  if (b.progress <= 0 && !b.last_opened && !b.location) return "new";
  return "reading";
}

export function pct(p: number): string {
  return `${Math.min(100, Math.max(0, Math.floor(p * 100)))}%`;
}

export function relativeTime(ms: number): string {
  if (!ms) return "";
  const s = (Date.now() - ms) / 1000;
  if (s < 60) return "just now";
  const m = s / 60;
  if (m < 60) return `${Math.floor(m)}m ago`;
  const h = m / 60;
  if (h < 24) return `${Math.floor(h)}h ago`;
  const d = h / 24;
  if (d < 2) return "yesterday";
  if (d < 7) return `${Math.floor(d)} days ago`;
  return new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function fmtSize(bytes: number): string {
  if (!bytes) return "";
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return `${(bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} MB`;
}

export type MenuItem = {
  label: string;
  icon: import("../common/icons").IconName;
  danger?: boolean;
  action: () => void;
};
