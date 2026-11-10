// Small, dependency-free helpers shared across the UI.

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** Compact relative time: "now", "5m", "3h", "2d", "Mar 4", "Mar 4, 2023". */
export function relativeTime(ms: number, now = Date.now()): string {
  if (!ms) return "";
  const d = now - ms;
  if (d < MIN) return "now";
  if (d < HOUR) return `${Math.floor(d / MIN)}m`;
  if (d < DAY) return `${Math.floor(d / HOUR)}h`;
  if (d < 7 * DAY) return `${Math.floor(d / DAY)}d`;
  const date = new Date(ms);
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  return date.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
  });
}

/** Longer relative time for prose: "just now", "5 minutes ago", "yesterday". */
export function timeAgo(ms: number, now = Date.now()): string {
  if (!ms) return "never";
  const d = now - ms;
  const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
  if (d < MIN) return "just now";
  if (d < HOUR) return rtf.format(-Math.floor(d / MIN), "minute");
  if (d < DAY) return rtf.format(-Math.floor(d / HOUR), "hour");
  if (d < 30 * DAY) return rtf.format(-Math.floor(d / DAY), "day");
  return fullDate(ms);
}

/** "Tuesday, March 4, 2025 at 9:41 AM" style. */
export function fullDate(ms: number): string {
  if (!ms) return "";
  return new Date(ms).toLocaleString(undefined, {
    weekday: "short",
    month: "long",
    day: "numeric",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

export function originOf(url: string): string {
  try {
    return new URL(url).origin;
  } catch {
    return "";
  }
}

export function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** Favicon URL for a feed: `${origin}/favicon.ico` of site_url (or feed url). */
export function faviconUrl(siteUrl: string, feedUrl = ""): string {
  const o = originOf(siteUrl || feedUrl) || originOf(feedUrl);
  return o ? `${o}/favicon.ico` : "";
}

/** Stable hue 0..359 from a string, for generated letter avatars. */
export function hueFor(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0;
  return h % 360;
}

export function firstLetter(s: string): string {
  const m = s.trim().match(/[\p{L}\p{N}]/u);
  return (m ? m[0] : "•").toUpperCase();
}

export function debounce<A extends unknown[]>(fn: (...a: A) => void, ms: number) {
  let t: ReturnType<typeof setTimeout> | undefined;
  const d = (...a: A) => {
    clearTimeout(t);
    t = setTimeout(() => fn(...a), ms);
  };
  d.cancel = () => clearTimeout(t);
  return d;
}

export function errMsg(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

/** True when a keyboard event target is a text field (so shortcuts should be ignored). */
export function isTyping(e: Event): boolean {
  const t = e.target as HTMLElement | null;
  if (!t) return false;
  return t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName);
}
