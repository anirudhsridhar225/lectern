// Checks on the design tokens (src/app.css) and the EPUB reader's in-book colours.
// Run with `pnpm -C apps/client test` (plain `node --test`, no browser).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { themeRules } from "../src/components/readers/epubSupport.ts";

const THEMES = ["light", "dark", "sepia"];
const css = readFileSync(new URL("../src/app.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

// Light is the default; dark and sepia apply from <html data-theme>. Each also has a class for
// theming a subtree (the EPUB reader).
const SELECTORS = {
  light: [":root", ".theme-light"],
  dark: [':root[data-theme="dark"]', ".theme-dark"],
  sepia: [':root[data-theme="sepia"]', ".theme-sepia"],
};
const blocks = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => ({ selectors: sel.split(",").map((s) => s.trim()), body }));

/** Custom properties declared by a theme's block in app.css. */
function tokens(theme) {
  const found = blocks.filter((b) => b.selectors.includes(`.theme-${theme}`));
  assert.equal(found.length, 1, `expected one ${theme} block in app.css`);
  return Object.fromEntries([...found[0].body.matchAll(/(--[\w-]+|color-scheme)\s*:\s*([^;]+);/g)].map(([, k, v]) => [k, v.trim()]));
}

/** WCAG relative luminance of a #rrggbb colour. */
function luminance(hex) {
  assert.match(hex, /^#[0-9a-f]{6}$/i, `${hex} should be a #rrggbb colour`);
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

test("themes apply to <html> or an app-owned .theme-* subtree, nothing else", () => {
  for (const t of THEMES) {
    const found = blocks.filter((b) => b.selectors.includes(`.theme-${t}`));
    assert.deepEqual(found.map((b) => b.selectors), [SELECTORS[t]], `${t} selectors`);
  }
  // Feed articles keep data-* attributes: a bare [data-theme] selector would let them re-theme themselves.
  for (const b of blocks) {
    for (const sel of b.selectors) {
      assert.ok(!sel.includes("data-theme") || sel.startsWith(":root["), `"${sel}" matches data-theme outside <html>`);
    }
  }
});

test("every theme defines the same tokens", () => {
  const light = Object.keys(tokens("light")).sort();
  for (const name of ["--bg", "--fg", "--border", "--accent", "--accent-fg", "--danger", "--danger-fg", "--danger-soft", "--shadow"]) {
    assert.ok(light.includes(name), `light theme is missing ${name}`);
  }
  for (const t of THEMES) assert.deepEqual(Object.keys(tokens(t)).sort(), light, `${t} tokens differ from light`);
});

test("text stays readable on every surface", () => {
  for (const t of THEMES) {
    const c = tokens(t);
    for (const surface of ["--bg", "--bg-elev", "--bg-sunken"]) {
      assert.ok(contrast(c["--fg"], c[surface]) >= 7, `${t}: --fg on ${surface}`);
      assert.ok(contrast(c["--fg-muted"], c[surface]) >= 4, `${t}: --fg-muted on ${surface}`);
    }
    // Native controls and scrollbars in a .theme-* subtree follow the block's own color-scheme.
    assert.equal(c["color-scheme"], luminance(c["--bg"]) > 0.5 ? "light" : "dark", `${t}: color-scheme`);
    assert.ok(contrast(c["--accent-fg"], c["--accent"]) >= 4.5, `${t}: --accent-fg on --accent`);
    assert.ok(contrast(c["--danger-fg"], c["--danger"]) >= 4.5, `${t}: --danger-fg on --danger`);
    assert.ok(contrast(c["--danger"], c["--bg"]) >= 4.5, `${t}: --danger on --bg`);
  }
});

test("the accent is the ink, so it never relies on hue", () => {
  for (const t of THEMES) {
    const c = tokens(t);
    assert.ok(contrast(c["--accent"], c["--bg"]) >= 7, `${t}: --accent on --bg`);
    assert.ok(contrast(c["--accent"], c["--fg"]) < 1.25, `${t}: --accent should be (near) the text colour`);
  }
});

test("links inside a book are underlined, since they share the text colour", () => {
  for (const t of THEMES) {
    const rules = themeRules(t);
    const link = rules[`body.${t} a, body.${t} a *`];
    assert.ok(link, `${t}: no link rule`);
    // Only real links (a[href]), not anchors used as targets, and the book's own CSS can't undo it.
    assert.equal(rules[`body.${t} a:any-link`]?.["text-decoration"], "underline !important", `${t}: links are not underlined`);
    assert.equal(link.color, rules[`body.${t}`].color, `${t}: link colour should be the body ink`);
  }
});
