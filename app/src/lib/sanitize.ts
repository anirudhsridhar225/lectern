// Sanitize feed HTML for display: DOMPurify + URL absolutization + lazy images.
import DOMPurify from "dompurify";

const purify = DOMPurify(window);
let base = "";

const YT = /^https:\/\/(www\.)?(youtube\.com|youtube-nocookie\.com)\/embed\//i;
const VIMEO = /^https:\/\/player\.vimeo\.com\/video\//i;

function abs(u: string): string {
  if (!u) return u;
  try {
    return new URL(u, base || undefined).href;
  } catch {
    return u;
  }
}

purify.addHook("uponSanitizeElement", (node, data) => {
  if (data.tagName === "iframe") {
    const src = (node as Element).getAttribute("src") || "";
    if (!YT.test(abs(src)) && !VIMEO.test(abs(src))) node.parentNode?.removeChild(node);
  }
});

purify.addHook("afterSanitizeAttributes", (node) => {
  const el = node as Element;
  const tag = el.tagName;
  if (!tag) return;
  if (tag === "A") {
    const href = el.getAttribute("href");
    if (href && !href.startsWith("#")) el.setAttribute("href", abs(href));
    el.setAttribute("rel", "noopener noreferrer");
    el.removeAttribute("target");
  } else if (tag === "IMG" || tag === "SOURCE" || tag === "VIDEO" || tag === "AUDIO") {
    const lazy = el.getAttribute("data-src") || el.getAttribute("data-lazy-src");
    if (lazy && (!el.getAttribute("src") || el.getAttribute("src")!.startsWith("data:"))) el.setAttribute("src", lazy);
    const src = el.getAttribute("src");
    if (src) el.setAttribute("src", abs(src));
    const srcset = el.getAttribute("srcset");
    if (srcset)
      el.setAttribute(
        "srcset",
        srcset
          .split(",")
          .map((part) => {
            const [u, ...rest] = part.trim().split(/\s+/);
            return [abs(u), ...rest].join(" ");
          })
          .join(", "),
      );
    if (tag === "IMG") {
      el.setAttribute("loading", "lazy");
      el.setAttribute("decoding", "async");
      el.removeAttribute("width");
      el.removeAttribute("height");
    }
    const poster = el.getAttribute("poster");
    if (poster) el.setAttribute("poster", abs(poster));
  } else if (tag === "IFRAME") {
    el.setAttribute("src", abs(el.getAttribute("src") || ""));
    el.setAttribute("loading", "lazy");
    el.setAttribute("allowfullscreen", "");
    el.setAttribute("sandbox", "allow-scripts allow-same-origin allow-presentation");
  }
  el.removeAttribute("style");
});

/** Returns safe HTML. `baseUrl` (article link) resolves relative URLs. */
export function sanitizeArticle(html: string, baseUrl: string): string {
  base = baseUrl;
  try {
    return purify.sanitize(html, {
      ADD_TAGS: ["iframe"],
      ADD_ATTR: ["allowfullscreen", "frameborder", "loading", "decoding", "data-src", "data-lazy-src"],
      FORBID_TAGS: ["style", "script", "form", "input", "button", "textarea", "select", "object", "embed"],
      FORBID_ATTR: ["style", "class", "id"],
    }) as string;
  } finally {
    base = "";
  }
}
