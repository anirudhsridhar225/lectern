/// <reference types="vite/client" />
// Frontend metadata extraction for imported books (title, author, cover JPEG).
// Also hosts the shared, lazily-loaded pdf.js / epub.js loaders used by the readers.
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { api, type Book } from "./api";

type PdfJs = typeof import("pdfjs-dist");
let pdfjsPromise: Promise<PdfJs> | null = null;

/** pdf.js with the worker configured. Loaded on demand (keeps the initial bundle small). */
export function getPdfjs(): Promise<PdfJs> {
  pdfjsPromise ??= import("pdfjs-dist").then(
    (m) => {
      m.GlobalWorkerOptions.workerSrc = workerUrl;
      return m;
    },
    (e) => {
      pdfjsPromise = null; // allow a retry instead of caching the failure
      throw e;
    },
  );
  return pdfjsPromise;
}

/**
 * Options for getDocument(). The asset URLs point at copies of pdfjs-dist's cmaps/,
 * standard_fonts/ and wasm/ directories served from /pdfjs/ (see report); if they are
 * missing pdf.js degrades gracefully (system fonts, no CJK cmaps / JPX images).
 */
export function pdfDocOptions(data: Uint8Array) {
  return {
    data,
    isEvalSupported: false,
    cMapUrl: "/pdfjs/cmaps/",
    cMapPacked: true,
    standardFontDataUrl: "/pdfjs/standard_fonts/",
    wasmUrl: "/pdfjs/wasm/",
  };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
let epubPromise: Promise<any> | null = null;
/** epub.js default export (the `ePub` factory), loaded on demand. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function getEpubjs(): Promise<(input: ArrayBuffer, opts?: object) => any> {
  epubPromise ??= import("epubjs").then(
    (m) => m.default,
    (e) => {
      epubPromise = null;
      throw e;
    },
  );
  return epubPromise;
}

/**
 * Some EPUBs list a spine entry whose id isn't in the manifest (converters like to add a
 * `cover` that was never written). epub.js gives such a section no URL and then throws
 * deep inside a promise when asked to show it, so the book never opens. Mark those
 * sections non-linear: first(), next(), prev() and location generation all skip them.
 * Returns how many readable sections are left.
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function skipBrokenSpineItems(epub: any): number {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const items: any[] = epub?.spine?.spineItems ?? [];
  for (const s of items) if (!s.href || !s.url) s.linear = false;
  // An empty table-of-contents page in the reading order would be a blank first page.
  if (epub?.navigation?.toc?.length === 0) {
    for (const s of items) if ((s.properties ?? []).includes("nav")) s.linear = false;
  }
  // Never hide everything: a book with only "broken" sections should still try to open.
  if (!items.some((s) => s.linear)) for (const s of items) if (s.href && s.url) s.linear = true;
  return items.filter((s) => s.linear).length;
}

/**
 * Rejects if `p` hasn't settled within `ms`. epub.js has promises that never settle on a
 * malformed book (a manifest nav file missing from the zip leaves `loaded.navigation`
 * pending forever), so every await on it needs a way out.
 */
export function withTimeout<T>(p: Promise<T>, ms: number, message: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([
    p,
    new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error(message)), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}

/** Exact ArrayBuffer for a Uint8Array view (copying only when it is a sub-view). */
export function toArrayBuffer(u8: Uint8Array): ArrayBuffer {
  if (u8.byteOffset === 0 && u8.byteLength === u8.buffer.byteLength && u8.buffer instanceof ArrayBuffer) {
    return u8.buffer;
  }
  return u8.slice().buffer as ArrayBuffer;
}

export interface ExtractedMeta {
  title: string;
  author: string;
  cover: string; // data: URL or ""
}

const COVER_W = 300;

function cleanPdfTitle(t: unknown): string {
  if (typeof t !== "string") return "";
  let s = t.replace(/\0/g, "").trim();
  s = s.replace(/^Microsoft (Word|PowerPoint|Excel) - /i, "");
  if (!s) return "";
  if (/^(untitled|unknown|title|document|none|null)$/i.test(s)) return "";
  if (/\.(pdf|docx?|pptx?|xlsx?|tex|dvi|ps|indd|rtf|odt|txt)$/i.test(s)) return "";
  if (/^[\w-]+\.\w{2,4}$/.test(s)) return "";
  return s;
}

function cleanAuthor(a: unknown): string {
  if (typeof a !== "string") return "";
  const s = a.replace(/\0/g, "").trim();
  if (/^(unknown|anonymous|administrator|admin|user|owner)$/i.test(s)) return "";
  return s;
}

export async function extractPdfMeta(bytes: Uint8Array): Promise<ExtractedMeta> {
  const pdfjs = await getPdfjs();
  // pdf.js transfers the buffer to its worker: give it a copy so callers keep theirs.
  const task = pdfjs.getDocument(pdfDocOptions(bytes.slice()));
  const doc = await task.promise;
  let title = "";
  let author = "";
  let cover = "";
  try {
    try {
      const md = await doc.getMetadata();
      const info = (md.info ?? {}) as Record<string, unknown>;
      title = cleanPdfTitle(info.Title) || cleanPdfTitle(md.metadata?.get("dc:title"));
      author = cleanAuthor(info.Author) || cleanAuthor(md.metadata?.get("dc:creator"));
    } catch {
      /* metadata is optional */
    }
    try {
      const page = await doc.getPage(1);
      const base = page.getViewport({ scale: 1 });
      const viewport = page.getViewport({ scale: COVER_W / base.width });
      const canvas = document.createElement("canvas");
      canvas.width = Math.round(viewport.width);
      canvas.height = Math.round(viewport.height);
      await page.render({ canvas, viewport, background: "#ffffff" }).promise;
      cover = canvas.toDataURL("image/jpeg", 0.8);
      canvas.width = canvas.height = 0;
    } catch (e) {
      console.warn("PDF cover render failed", e);
    }
  } finally {
    void task.destroy();
  }
  return { title, author, cover };
}

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("cover image failed to load"));
    img.src = src;
  });
}

function imageToJpeg(img: HTMLImageElement): string {
  const w = Math.min(COVER_W, img.naturalWidth || COVER_W);
  const h = Math.round((img.naturalHeight / img.naturalWidth) * w) || Math.round(w * 1.5);
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d")!;
  ctx.fillStyle = "#ffffff"; // JPEG has no alpha
  ctx.fillRect(0, 0, w, h);
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, 0, 0, w, h);
  const url = canvas.toDataURL("image/jpeg", 0.8);
  canvas.width = canvas.height = 0;
  return url;
}

export async function extractEpubMeta(bytes: Uint8Array): Promise<ExtractedMeta> {
  const ePub = await getEpubjs();
  const book = ePub(bytes.slice().buffer as ArrayBuffer);
  let title = "";
  let author = "";
  let cover = "";
  try {
    const md = await withTimeout<{ title?: string; creator?: string }>(book.loaded.metadata, 20000, "EPUB metadata timed out");
    title = (md?.title ?? "").trim();
    author = (md?.creator ?? "").trim();
    try {
      const url: string | null = await withTimeout(book.coverUrl(), 20000, "EPUB cover timed out");
      if (url) cover = imageToJpeg(await loadImage(url));
    } catch (e) {
      console.warn("EPUB cover extraction failed", e);
    }
  } finally {
    // epub.js is still unpacking when the metadata arrives; destroying it mid-way throws
    // inside its own promise chain. Let that settle first.
    try { await withTimeout(book.loaded.navigation, 5000, "EPUB navigation timed out"); } catch { /* ignore */ }
    try { book.destroy(); } catch { /* ignore */ }
  }
  return { title, author, cover };
}

export function fallbackTitle(fileName: string): string {
  const base = (fileName.split(/[\\/]/).pop() ?? fileName).replace(/\.(epub|pdf)$/i, "");
  return base.replace(/_+/g, " ").replace(/\s+/g, " ").trim() || fileName || "Untitled";
}

/** Whether the stored title is just a placeholder derived from the file name. */
function isPlaceholderTitle(book: Book): boolean {
  const t = (book.title ?? "").trim();
  if (!t) return true;
  const stem = (book.file_name.split(/[\\/]/).pop() ?? "").replace(/\.(epub|pdf)$/i, "");
  return t === book.file_name || t === stem || t === fallbackTitle(book.file_name);
}

/**
 * Extract metadata for a freshly imported book and persist it with updateBookMeta.
 * Only fills in fields that are missing / placeholders. Returns the updated book.
 */
export async function enrichBook(book: Book, bytes?: Uint8Array): Promise<Book> {
  const data = bytes ?? (await api.bookFile(book.id));
  let meta: ExtractedMeta = { title: "", author: "", cover: "" };
  try {
    meta = book.kind === "pdf" ? await extractPdfMeta(data) : await extractEpubMeta(data);
  } catch (e) {
    console.warn("metadata extraction failed", e);
  }
  const patch: { title?: string; author?: string; cover?: string } = {};
  if (isPlaceholderTitle(book)) {
    const t = meta.title || fallbackTitle(book.file_name);
    if (t !== book.title) patch.title = t;
  }
  if (!book.author && meta.author) patch.author = meta.author;
  if (!book.cover && meta.cover) patch.cover = meta.cover;
  if (Object.keys(patch).length) await api.updateBookMeta(book.id, patch);
  return { ...book, ...patch };
}
