// Helpers for the EPUB reader: settings, in-book theme colours, injected CSS and content sanitizing.
// tests/theme.test.mjs imports this file straight into Node (type stripping only): keep it free
// of imports and of TypeScript that needs compiling (enums, namespaces).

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
 * Text colours inside the book. The book renders in an iframe that cannot see the app's CSS
 * variables, so these repeat the ink of each theme in app.css (slightly softer in dark).
 * Links are the ink too; themeRules underlines them.
 */
const TEXT: Record<EpubTheme, { fg: string; sel: string }> = {
  light: { fg: "#000000", sel: "rgba(0,0,0,.2)" },
  sepia: { fg: "#3b2f25", sel: "rgba(59,47,37,.22)" },
  dark: { fg: "#d6d6d6", sel: "rgba(255,255,255,.28)" },
};

/** epub.js theme rules. Scoped by the class epub.js puts on <body> so stale sheets never clash. */
export function themeRules(t: EpubTheme): Record<string, Record<string, string>> {
  const c = TEXT[t];
  const b = `body.${t}`;
  const rules: Record<string, Record<string, string>> = {
    [b]: { color: `${c.fg} !important`, background: "transparent !important" },
    [`${b} a, ${b} a *`]: { color: `${c.fg} !important` },
    [`${b} a:any-link`]: { "text-decoration": "underline !important", "text-underline-offset": "2px" },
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
