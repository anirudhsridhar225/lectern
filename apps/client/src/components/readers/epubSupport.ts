// Helpers for the EPUB reader: settings, theme palettes, injected CSS and content sanitizing.

export type EpubTheme = "light" | "sepia" | "dark";
export type EpubSettings = {
  fontSize: number; // percent
  font: "original" | "serif" | "sans";
  lineHeight: number;
  margin: "narrow" | "normal" | "wide";
  theme: "auto" | EpubTheme;
  flow: "paginated" | "scrolled";
};

const KEY = "lectern.epub.settings";
export const DEFAULT_SETTINGS: EpubSettings = {
  fontSize: 100,
  font: "original",
  lineHeight: 1.55,
  margin: "normal",
  theme: "auto",
  flow: "paginated",
};

export function loadSettings(): EpubSettings {
  try {
    return { ...DEFAULT_SETTINGS, ...JSON.parse(localStorage.getItem(KEY) || "{}") };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}
export function saveSettings(s: EpubSettings) {
  localStorage.setItem(KEY, JSON.stringify(s));
}

/**
 * Mirrors the design tokens in app.css. Duplicated on purpose: the book renders inside
 * an iframe that cannot see the app's CSS variables, and the reader may use a different
 * theme than the app (e.g. sepia book in a light app).
 */
export const PALETTES: Record<EpubTheme, Record<string, string>> = {
  light: {
    "--bg": "#f7f6f3", "--bg-elev": "#ffffff", "--bg-sunken": "#efede8", "--bg-hover": "rgba(0,0,0,.045)",
    "--fg": "#1d1c1a", "--fg-muted": "#6b6862", "--fg-faint": "#9c9890", "--border": "rgba(0,0,0,.08)",
    "--accent": "#c2410c", "--accent-fg": "#fff", "--accent-soft": "rgba(194,65,12,.1)",
    "--shadow": "0 1px 2px rgba(0,0,0,.05), 0 8px 24px rgba(0,0,0,.06)", "color-scheme": "light",
  },
  sepia: {
    "--bg": "#f4ecd8", "--bg-elev": "#fbf5e6", "--bg-sunken": "#ebe1c8", "--bg-hover": "rgba(91,70,54,.06)",
    "--fg": "#3b2f25", "--fg-muted": "#7a6656", "--fg-faint": "#a69280", "--border": "rgba(91,70,54,.14)",
    "--accent": "#a0522d", "--accent-fg": "#fff", "--accent-soft": "rgba(160,82,45,.12)",
    "--shadow": "0 1px 2px rgba(91,70,54,.08), 0 8px 24px rgba(91,70,54,.1)", "color-scheme": "light",
  },
  dark: {
    "--bg": "#141413", "--bg-elev": "#1c1c1a", "--bg-sunken": "#0f0f0e", "--bg-hover": "rgba(255,255,255,.05)",
    "--fg": "#ecebe7", "--fg-muted": "#a09d96", "--fg-faint": "#6d6a64", "--border": "rgba(255,255,255,.08)",
    "--accent": "#fb923c", "--accent-fg": "#1a0f07", "--accent-soft": "rgba(251,146,60,.14)",
    "--shadow": "0 1px 2px rgba(0,0,0,.4), 0 8px 24px rgba(0,0,0,.35)", "color-scheme": "dark",
  },
};

/** Body text colors inside the book (slightly softer than UI text in dark mode). */
const TEXT: Record<EpubTheme, { fg: string; link: string; sel: string }> = {
  light: { fg: "#1d1c1a", link: "#c2410c", sel: "rgba(194,65,12,.22)" },
  sepia: { fg: "#3b2f25", link: "#a0522d", sel: "rgba(160,82,45,.25)" },
  dark: { fg: "#dddbd5", link: "#fb923c", sel: "rgba(251,146,60,.3)" },
};

export function paletteStyle(t: EpubTheme): string {
  return Object.entries(PALETTES[t]).map(([k, v]) => `${k}:${v}`).join(";");
}

/** epub.js theme rules. Scoped by the class epub.js puts on <body> so stale sheets never clash. */
export function themeRules(t: EpubTheme): Record<string, Record<string, string>> {
  const c = TEXT[t];
  const b = `body.${t}`;
  const rules: Record<string, Record<string, string>> = {
    [b]: { color: `${c.fg} !important`, background: "transparent !important" },
    [`${b} a, ${b} a *`]: { color: `${c.link} !important` },
    [`${b} ::selection`]: { background: c.sel },
  };
  if (t !== "light") {
    // Books often hardcode black text / white boxes; force readable colors in tinted themes.
    rules[`${b} *:not(a):not(img):not(svg):not(svg *)`] = {
      color: "inherit !important",
      "background-color": "transparent !important",
      "border-color": "currentColor !important",
    };
  }
  if (t === "dark") rules[`${b} img`] = { filter: "brightness(.88)" };
  return rules;
}

const SERIF = `"Literata", "Iowan Old Style", "Charter", "Palatino Linotype", Georgia, serif`;
const SANS = `"Inter", system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;

/** Typography CSS injected into every section (replaced in place on change). */
export function typeCss(s: EpubSettings): string {
  const fam = s.font === "serif" ? SERIF : s.font === "sans" ? SANS : "";
  return `
html { -webkit-text-size-adjust: 100%; text-size-adjust: 100%; }
html, body { background: transparent !important; }
body { text-rendering: optimizeLegibility; -webkit-font-smoothing: antialiased; overflow-wrap: break-word;
  ${fam ? `font-family: ${fam} !important;` : ""} }
${fam ? `body *:not(code):not(pre):not(kbd):not(samp):not(tt):not(pre *) { font-family: inherit !important; }` : ""}
p, li, blockquote, dd, dt { line-height: ${s.lineHeight} !important; }
body { line-height: ${s.lineHeight}; }
p { widows: 2; orphans: 2; }
img, svg, video { max-width: 100% !important; height: auto; }
pre { white-space: pre-wrap; }
`;
}

/**
 * Strip anything executable from a section before it's rendered. We need `allow-scripts`
 * on the iframe sandbox because WebKit (iOS / Linux) doesn't deliver parent-attached event
 * listeners otherwise — so book-supplied scripts must never reach the DOM.
 */
export function sanitizeSection(doc: Document) {
  doc
    .querySelectorAll('script, iframe, frame, frameset, object, embed, applet, meta[http-equiv="refresh" i], form, portal')
    .forEach((el) => el.remove());
  doc.querySelectorAll("animate, set, animateMotion, animateTransform").forEach((el) => {
    const attr = (el.getAttribute("attributeName") || "").toLowerCase();
    if (attr.includes("href") || attr.startsWith("on")) el.remove();
  });
  const all = doc.getElementsByTagName("*");
  for (let i = 0; i < all.length; i++) {
    const el = all[i];
    for (const a of Array.from(el.attributes)) {
      const n = a.name.toLowerCase();
      if (n.startsWith("on")) el.removeAttribute(a.name);
      else if (
        (n === "href" || n === "xlink:href" || n === "src" || n === "action" || n === "formaction" || n === "data") &&
        /^\s*(javascript|vbscript|data:text\/html)/i.test(a.value)
      ) {
        el.removeAttribute(a.name);
      }
    }
  }
}
