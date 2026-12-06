// Devices + selective-sync UI (P2P phase 3a) in headless Chromium.
//
// Serves the built client (apps/client/dist) and replaces the Tauri bridge with an
// in-memory backend that records every command. The flows are driven through the real
// UI; each check asserts both what the user sees and the exact command + arguments the
// Rust core would receive. The P2P behaviour behind those commands has its own
// multi-node tests (apps/client/src-tauri/src/p2p/tests.rs).
//
//   pnpm -C apps/client build && node scripts/e2e/devices-ui.mjs
//
// Screenshots go to $LECTERN_E2E_SHOTS (default: a temp dir, printed at the end).
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, existsSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, extname, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const dist = join(root, "apps/client/dist");
if (!existsSync(join(dist, "index.html"))) throw new Error("build the client first: pnpm -C apps/client build");
const shots = process.env.LECTERN_E2E_SHOTS ?? mkdtempSync(join(tmpdir(), "lectern-devices-ui-"));
mkdirSync(shots, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failures = 0;
const check = (ok, msg) => { console.log(`${ok ? "PASS" : "FAIL"}  ${msg}`); if (!ok) failures++; };

// --- Static server for the built app ---------------------------------------------
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".png": "image/png" };
const http = createServer((req, res) => {
  const path = new URL(req.url, "http://x").pathname;
  let file = join(dist, path === "/" ? "index.html" : path);
  if (!file.startsWith(dist) || !existsSync(file)) file = join(dist, "index.html");
  res.setHeader("content-type", types[extname(file)] ?? "application/octet-stream");
  res.end(readFileSync(file));
});
await new Promise((r) => http.listen(0, "127.0.0.1", r));
const APP = `http://127.0.0.1:${http.address().port}/`;

// --- Fake Rust core, injected before the app loads -----------------------------------
// Mirrors the command signatures in src-tauri (argument names are Tauri's camelCase).
const FAKE_CORE = String.raw`(() => {
  const BOOK = "a".repeat(64);
  const s = {
    name: "Test laptop", nodeId: "n-self",
    peers: [],
    categories: [["feed", true], ["article_state", true], ["book", true], ["book_progress", true]],
    default_scope: "synced", download_policy: "auto",
    books: [{ id: BOOK, kind: "epub", title: "A Field Guide", author: "Ada", file_name: "guide.epub", size: 1000,
              added_at: 1, cover: "", progress: 0.4, location: "", last_opened: 2, local: true, scope: "synced" }],
  };
  const calls = []; window.__calls = calls; window.__core = s;
  // A second device joins with the pairing key: the core adds it and says so, then (like
  // commands.rs) sends p2p-synced so the UI reloads.
  const joined = (name) => {
    window.__emit("p2p-pair", { type: "joined", name });
    window.__emit("p2p-synced", { pulled: 0, peers_ok: 0, peers_failed: 0, downloaded: 0 });
  };
  window.__joinFromOtherDevice = () => {
    s.peers.push({ node_id: "n-phone", name: "Pixel 9", added_at: Date.now(), last_seen: Date.now(), last_error: "" });
    joined("Pixel 9");
  };
  // The same device pairs again (a reinstall that kept its key): no new peer, same events.
  window.__rejoin = () => joined("Pixel 9");
  // Code pairing (lectern/pair-code/1): a device nearby with "Pair a device" open.
  s.nearby = [{ node_id: "n-tablet", name: "Galaxy Tab" }];
  s.pairingOpen = false; s.decisions = [];
  const listeners = {};
  // Deliver a Rust → UI event the way Tauri does: to each registered callback.
  window.__emit = (event, payload) => (listeners[event] ?? []).forEach((h) => window["_" + h]?.({ event, id: 0, payload }));
  // Someone on the network picks this device while "Pair a device" is open.
  window.__hostRequest = () => window.__emit("p2p-pair", { type: "code", session: 7, name: "Galaxy Tab", code: "482 913", host: true });
  window.__pairDone = (session, name, error = null) => {
    if (!error) s.peers.push({ node_id: "n-" + session, name, added_at: Date.now(), last_seen: Date.now(), last_error: "" });
    window.__emit("p2p-pair", { type: "done", session, name, error });
  };
  const fail = (m) => { throw m; };
  const status = () => ({ node_id: s.nodeId, name: s.name, peers: s.peers });
  const handlers = {
    secret_store_status: () => ({ available: true, detail: "", os: "linux" }),
    list_feeds: () => [], feed_counts: () => ({ all_unread: 0, starred: 0 }), list_articles: () => [],
    refresh_feeds: () => ({ updated: 0, new_articles: 0, errors: [] }),
    list_books: () => s.books,
    p2p_status: status,
    p2p_create_invite: () => ({
      // Real tickets are ~500 characters of unbroken base64; the layout has to cope with that.
      ticket: "lectern1:" + "eyJhZGRyIjp7fSwidG9rZW4iOiJ0In0".repeat(16), expires_at: Date.now() + 600000,
      qr_svg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" data-test="qr"><rect x="1" y="1" width="7" height="7" fill="currentColor"/></svg>',
    }),
    p2p_pair: ({ ticket }) => {
      if (!ticket.startsWith("lectern1:")) fail("Not a Lectern pairing ticket");
      s.peers.push({ node_id: "n-desk", name: "Desktop", added_at: Date.now(), last_seen: Date.now(), last_error: "" });
      return "Desktop";
    },
    p2p_set_pairing_open: ({ open }) => { s.pairingOpen = open; },
    p2p_nearby: () => s.nearby,
    p2p_pair_nearby: ({ nodeId }) => {
      const d = s.nearby.find((n) => n.node_id === nodeId) ?? fail("not nearby");
      return { session: 9, name: d.name, code: "105 774" };
    },
    p2p_pair_decide: ({ session, accept }) => { s.decisions.push({ session, accept }); return true; },
    // A device can be out of reach: its error shows on the row and in the toast.
    p2p_sync_now: () => {
      if (!s.peers.length) return null;
      // A device that removed this one says so, and drops off the list (core: mark_removed_me).
      const removedBy = s.peers.filter((p) => p.node_id === s.removedMe).map((p) => p.name);
      s.peers = s.peers.filter((p) => p.node_id !== s.removedMe);
      s.removedMe = null;
      s.peers = s.peers.map((p) => ({ ...p, last_seen: Date.now(), last_error: s.unreachable === p.node_id ? "timed out connecting" : "" }));
      const failed = s.peers.filter((p) => p.last_error).length;
      return { pulled: 1, peers_ok: s.peers.length - failed, peers_failed: failed, downloaded: 0, removed_by: removedBy };
    },
    p2p_revoke: ({ nodeId }) => { s.peers = s.peers.filter((p) => p.node_id !== nodeId); },
    p2p_set_device_name: ({ name }) => { s.name = name; },
    get_sync_settings: () => ({ categories: s.categories, default_scope: s.default_scope, download_policy: s.download_policy }),
    set_sync_category: ({ kind, enabled }) => { s.categories = s.categories.map(([k, v]) => [k, k === kind ? enabled : v]); },
    set_default_scope: ({ scope }) => { s.default_scope = scope; },
    set_download_policy: ({ policy }) => { s.download_policy = policy; },
    set_scope: ({ kind, id, scope }) => { if (kind === "book") s.books = s.books.map((b) => (b.id === id ? { ...b, scope } : b)); },
    remove_download: ({ id }) => { s.books = s.books.map((b) => (b.id === id ? { ...b, local: false } : b)); },
  };
  let cb = 0;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (f, once) => { const id = ++cb; window["_" + id] = (...a) => { if (once) delete window["_" + id]; return f?.(...a); }; return id; },
    unregisterCallback: (id) => delete window["_" + id],
    convertFileSrc: (p) => p,
    invoke: async (cmd, args = {}) => {
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return args.handler; }
      if (cmd.startsWith("plugin:")) return null;
      calls.push({ cmd, args: JSON.parse(JSON.stringify(args)) });
      const h = handlers[cmd];
      if (!h) return null;
      // Real IPC serializes: hand back a fresh copy, never the core's own objects.
      const out = h(args);
      return out === undefined ? null : JSON.parse(JSON.stringify(out));
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
})();`;

// --- Chromium + CDP ------------------------------------------------------------------
// --disable-extensions: an extension installed for every profile on the machine (a
// chromium-flags.conf --load-extension, or one that opens a sign-in tab at startup) can
// open a tab of its own, which puts this page in the background; a hidden page never
// finishes Svelte's outros and gets no touch input, so dialogs stay open and drags do nothing.
const port = 9336;
const chrome = spawn(process.env.LECTERN_E2E_CHROMIUM || "chromium", ["--headless=new", "--disable-extensions", `--remote-debugging-port=${port}`, `--user-data-dir=${mkdtempSync(join(tmpdir(), "dv-"))}`, "--no-first-run", "about:blank"], { stdio: "ignore" });
// A failed step throws out of the script: don't leave Chrome holding the port for the next run.
process.on("exit", () => chrome.kill());
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => process.exit(1));
let targets;
for (let i = 0; i < 50; i++) { try { targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json(); break; } catch { await sleep(200); } }
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const pending = new Map(); const errors = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { const { res, rej } = pending.get(msg.id); pending.delete(msg.id); msg.error ? rej(new Error(msg.error.message)) : res(msg.result); }
  else if (msg.method === "Runtime.exceptionThrown") errors.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
};
const cdp = (method, params = {}) => new Promise((res, rej) => { const i = ++id; pending.set(i, { res, rej }); ws.send(JSON.stringify({ id: i, method, params })); });
const evaluate = async (expr) => {
  const r = await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
};
const J = JSON.stringify;
const text = () => evaluate("document.body.innerText");
// Wait until `pred` (a JS expression) is truthy; fail the check instead of hanging.
const until = async (pred, ms = 5000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await evaluate(`!!(${pred})`)) return true; await sleep(50); }
  return false;
};
// innerText follows CSS (headings are text-transform: uppercase), so compare case-insensitively.
const hasText = (t) => `document.body.innerText.toLowerCase().includes(${J(t.toLowerCase())})`;
// Click the first visible button whose text contains `label` (optionally inside `scope`).
const clickButton = (label, scope = "body") => evaluate(`(() => {
  const b = [...document.querySelectorAll(${J(scope)} + " button")].find((b) => b.offsetParent !== null && b.innerText.trim().includes(${J(label)}));
  if (!b) throw new Error("no button " + ${J(label)});
  b.click();
})()`);
const type = (sel, value) => evaluate(`(() => {
  const el = document.querySelector(${J(sel)});
  el.value = ${J(value)}; el.dispatchEvent(new Event("input", { bubbles: true }));
})()`);
const lastCall = (cmd) => evaluate(`JSON.stringify(window.__calls.filter((c) => c.cmd === ${J(cmd)}).at(-1)?.args ?? null)`).then(JSON.parse);
const same = (a, b) => J(a) === J(b);
const shot = async (name) => {
  const { data } = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(shots, `${name}.png`), Buffer.from(data, "base64"));
};
const viewport = (width, height, mobile = false) =>
  cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
const engaged = () => evaluate(`(() => { const d = document.querySelector("[role=dialog]"); return !!d && d.classList.contains("dragging") && !!d.style.transform; })()`);
// A one-finger drag from (x, y) by dy, in steps, as real touch events.
const drag = async (x, y, dy, steps = 8) => {
  await cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
  for (let i = 1; i <= steps; i++) {
    await cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (dy * i) / steps }] });
    await sleep(16);
  }
  await cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
};
// The middle of the open sheet's title row (where a drag always moves the sheet).
const grip = () => evaluate(`JSON.stringify((() => { const r = document.querySelector("[role=dialog] header h2").getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })())`).then(JSON.parse);
const sheetBox = () => evaluate(`JSON.stringify((() => { const d = document.querySelector("[role=dialog]"); if (!d) return null; const r = d.getBoundingClientRect(); return { top: r.top, height: r.height, expanded: d.classList.contains("expanded") }; })())`).then(JSON.parse);

await cdp("Page.enable");
await cdp("Runtime.enable");
await cdp("Page.addScriptToEvaluateOnNewDocument", { source: FAKE_CORE });
await viewport(1280, 900);
await cdp("Page.navigate", { url: APP });
check(await until("document.querySelector('.app')", 10000), "app loads with the fake core");

// --- Settings → Devices --------------------------------------------------------------
await clickButton("Settings", "aside");
check(await until(hasText("Devices")), "Settings shows a Devices section");
check(await until(hasText("Not paired with anything yet")), "unpaired device says so");
check(await until(hasText("What syncs from this device")), "Settings shows What syncs");
check(!(await evaluate(["Sync server", "Sign in", "Server URL", "Signed-in devices", "Delete account"].map(hasText).join(" || "))), "no account or sync server anywhere in Settings");
await shot("01-settings-unpaired");

// Pair a device: QR + code + countdown, then the other device joins.
await clickButton("Pair a device");
check(await until("document.querySelector('.qr svg[data-test=qr]')"), "pairing dialog shows the QR code");
check(await until(hasText("lectern1:")), "pairing dialog shows the code as text");
check(await until("/expires in [0-9]+:[0-9]{2}/.test(document.body.innerText)"), "pairing key shows a countdown");
check(await until("window.__core.pairingOpen === true"), "opening Pair a device advertises it (p2p_set_pairing_open true)");
check(await evaluate(hasText("Join a device")), "pair dialog points the other device at Join a device");
await sleep(300); // let the dialog finish fading in
await shot("02-pair-dialog");

// Host side of code pairing: a nearby device picks this one; compare and confirm.
await evaluate("window.__hostRequest()");
check(await until(hasText("482 913")), "host shows the code to compare");
check(await evaluate(hasText("Galaxy Tab wants to pair")), "host names the device asking");
await shot("02b-host-compare");
await clickButton("Codes match");
check(same(await lastCall("p2p_pair_decide"), { session: 7, accept: true }), "confirm sends p2p_pair_decide {session, accept:true}");
check(await until(hasText("Waiting for Galaxy Tab to confirm")), "host waits for the other side");
await evaluate("window.__pairDone(7, 'Galaxy Tab', 'Cancelled on the other device')");
check(await until(hasText("Cancelled on the other device")), "a cancelled pairing shows why and returns to the QR code");
check(await until("document.querySelector('.qr')"), "back to the QR code after a cancel");
await evaluate("window.__hostRequest()");
await until(hasText("482 913"));
await clickButton("Doesn't match");
check(same(await lastCall("p2p_pair_decide"), { session: 7, accept: false }), "mismatch sends accept:false");
check(await until("document.querySelector('.qr')"), "mismatch returns to the QR code");
await evaluate("window.__hostRequest()");
await until(hasText("482 913"));
// A key used meanwhile (by some other device) doesn't cut the comparison short, but the key
// behind it is spent, so a fresh one is made for when the comparison ends.
const invites = await evaluate("window.__calls.filter((c) => c.cmd === 'p2p_create_invite').length");
await evaluate("window.__emit('p2p-pair', { type: 'joined', name: 'Old laptop' }); window.__emit('p2p-synced', { pulled: 0, peers_ok: 0, peers_failed: 0, downloaded: 0 })");
check(await until(hasText("Paired with Old laptop")), "a key pairing during a code comparison still says so");
check(await evaluate(hasText("482 913")), "and the comparison stays on screen");
check(await until(`window.__calls.filter((c) => c.cmd === 'p2p_create_invite').length === ${invites} + 1`), "and the used key is replaced with a new one");
await clickButton("Codes match");
await evaluate("window.__pairDone(7, 'Galaxy Tab')");
check(await until("!document.querySelector('.qr') && !" + hasText("482 913")), "dialog closes once both confirmed");
check(await until(hasText("Paired with Galaxy Tab")), "toast names the paired device");
check(await until("window.__core.pairingOpen === false"), "closing the dialog stops advertising");
check(await until(hasText("Paired with 1 other device")), "code-paired device is listed");

// Pairing with a key: start over unpaired.
await evaluate("window.__core.peers = []; window.__emit('p2p-synced', { pulled: 0, peers_ok: 0, peers_failed: 0, downloaded: 0 })");
check(await until(hasText("Not paired with anything yet")), "a p2p-synced event reloads the device list");
await clickButton("Pair a device");
await until("document.querySelector('.qr svg[data-test=qr]')");
await evaluate("window.__joinFromOtherDevice()");
check(await until("!document.querySelector('.qr')"), "dialog closes when the other device joins");
check(await until(hasText("Paired with Pixel 9")), "toast names the device that joined");
check(await until(hasText("Paired with 1 other device")), "summary counts paired devices");
// Pairing again with a key adds no device; the sheet has to close on the event, not a count.
await evaluate(`document.querySelectorAll(".toast button[aria-label=Dismiss]").forEach((b) => b.click())`);
await until("!document.querySelector('.toast')");
await clickButton("Pair a device");
await until("document.querySelector('.qr svg[data-test=qr]')");
await evaluate("window.__rejoin()");
check(await until("!document.querySelector('.qr')"), "dialog closes when an already-paired device pairs again");
check(await until(hasText("Paired with Pixel 9")), "and says it paired");
check(await until("!document.querySelector('body > .layer')"), "no dialog layer is left behind in <body>");

// Rename this device.
await clickButton("Rename");
await type("form.rename input", "Work laptop");
await clickButton("Save", "form.rename");
check(same(await lastCall("p2p_set_device_name"), { name: "Work laptop" }), "rename sends p2p_set_device_name {name}");
check(await until(hasText("Work laptop")), "new name shows");

// Join a device: nearby devices listed; pick one, compare, confirm.
await clickButton("Join a device");
check(await until(hasText("Galaxy Tab")), "Join lists nearby devices from p2p_nearby");
await sleep(300); await shot("03a-join-nearby");
await clickButton("Galaxy Tab", "[role=dialog]");
check(same(await lastCall("p2p_pair_nearby"), { nodeId: "n-tablet" }), "picking sends p2p_pair_nearby {nodeId}");
check(await until(hasText("105 774")), "joiner shows the code to compare");
await sleep(300); await shot("03b-join-compare");
await clickButton("Codes match");
check(same(await lastCall("p2p_pair_decide"), { session: 9, accept: true }), "joiner confirm sends p2p_pair_decide");
check(await until(hasText("Waiting for Galaxy Tab")), "joiner waits for the other side");
await evaluate("window.__pairDone(9, 'Galaxy Tab')");
check(await until(hasText("Paired with Galaxy Tab")), "joiner gets the paired toast");
check(await until("!" + hasText("105 774")), "join dialog closes");

// Closing the join dialog while the code is showing says no to the other device.
await clickButton("Join a device");
await until(hasText("Galaxy Tab"));
await clickButton("Galaxy Tab", "[role=dialog]");
await until(hasText("105 774"));
await evaluate("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");
check(await until("window.__core.decisions.at(-1)?.accept === false"), "closing during compare sends accept:false");

// The pairing key still works (other network, or no camera).
await clickButton("Join a device");
await clickButton("Use a QR code or pairing key instead");
await until("document.querySelector('#join-form textarea')");
await type("#join-form textarea", "not a ticket");
await evaluate("document.querySelector('button[form=join-form]').click()");
check(await until(hasText("Not a Lectern pairing ticket")), "bad pairing code shows the error inline");
await type("#join-form textarea", "lectern1:abc");
await evaluate("document.querySelector('button[form=join-form]').click()");
check(same(await lastCall("p2p_pair"), { ticket: "lectern1:abc" }), "pair sends p2p_pair {ticket}");
check(await until(hasText("Desktop")), "second peer is listed");

// Sync is up to the user: one button, and it says how it went.
check(await evaluate(`[...document.querySelectorAll('button.btn-primary')].some((b) => b.innerText.includes('Sync now'))`), "Sync now is the main action once paired");
check(!(await evaluate(hasText("relay"))) && !(await evaluate(hasText("Internet"))), "no relay or Internet settings");
await clickButton("Sync now");
check(await until("window.__calls.some((c) => c.cmd === 'p2p_sync_now')"), "Sync now sends p2p_sync_now");
check(await until(hasText("Synced")), "a good sync says Synced");
await evaluate("window.__core.unreachable = 'n-desk'");
await clickButton("Sync now");
check(await until(hasText("1 device was out of reach")), "an unreachable device is called out");
check(await until(hasText("Last attempt failed: timed out connecting")), "and its row shows why");
await evaluate("window.__core.unreachable = null");

// Desktop removed this device: Sync now says so and it drops off the list.
await evaluate(`document.querySelectorAll(".toast button[aria-label=Dismiss]").forEach((b) => b.click())`);
await until("!document.querySelector('.toast')");
await evaluate("window.__core.removedMe = 'n-desk'");
await clickButton("Sync now");
check(await until(hasText("Desktop removed this device. Pair again to sync with it.")), "a device that removed this one is named after Sync now");
check(await until(`![...document.querySelectorAll(".peers .row")].some((r) => r.innerText.includes("Desktop"))`), "and it's gone from the list");
check(await until(`[...document.querySelectorAll(".toast")].some((t) => t.innerText.trim() === "Synced")`), "the other device still synced");
// Found during a pull another device asked for (p2p-synced), it says so too.
await evaluate(`document.querySelectorAll(".toast button[aria-label=Dismiss]").forEach((b) => b.click())`);
await until("!document.querySelector('.toast')");
await evaluate("window.__emit('p2p-synced', { pulled: 0, peers_ok: 0, peers_failed: 0, downloaded: 0, removed_by: ['Tablet'] })");
check(await until(hasText("Tablet removed this device")), "a removal found by a background pull is named too");

// What syncs.
await evaluate(`document.querySelector('[role=switch][aria-label="Reading progress"]').click()`);
check(same(await lastCall("set_sync_category"), { kind: "book_progress", enabled: false }), "category switch sends set_sync_category");
check(await until(`document.querySelector('[role=switch][aria-label="Reading progress"]').getAttribute('aria-checked') === 'false'`), "category switch shows off");
await clickButton("This device only");
check(same(await lastCall("set_default_scope"), { scope: "local" }), "default scope sends set_default_scope");
await clickButton("Never");
check(same(await lastCall("set_download_policy"), { policy: "never" }), "download policy sends set_download_policy");
check(await until(hasText("never the files")), "policy hint updates");
await shot("03-settings-paired");

// Remove a device (with confirmation). It unpairs only this device and that one: the
// confirm says so, and the other paired devices stay.
const peerNames = () => evaluate(`[...document.querySelectorAll('.peers .row strong')].map((s) => s.innerText.trim())`);
const peersBefore = await peerNames();
check(same(peersBefore, ["Pixel 9", "Galaxy Tab"]), `(two paired devices before removing one: ${J(peersBefore)})`);
await evaluate(`[...document.querySelectorAll('.peers .row')].find((r) => r.innerText.includes('Pixel 9')).querySelector('button').click()`);
check(await until(hasText("Remove Pixel 9?")), "removing asks for confirmation");
const confirmText = await evaluate(`document.querySelector('[role=dialog]')?.innerText ?? ""`);
check(confirmText.includes("This device and Pixel 9 stop syncing with each other directly."), "the confirm says only this device and Pixel 9 stop syncing directly");
check(confirmText.includes("Pixel 9 stays paired with your other devices"), "the confirm says Pixel 9 stays paired with the other devices");
check(confirmText.includes("changes can still pass between the two through a device paired with both."), "the confirm says changes can still pass through a device paired with both");
check(confirmText.includes("What's already on each stays there. You can pair them again later."), "the confirm says data stays and they can pair again");
check(!/all (of )?your devices/i.test(confirmText), "the confirm doesn't say it leaves all of your devices");
await clickButton("Remove device");
check(same(await lastCall("p2p_revoke"), { nodeId: "n-phone" }), "remove sends p2p_revoke {nodeId}");
check(await until("!" + hasText("Pixel 9")), "removed device disappears");
check(same(await peerNames(), ["Galaxy Tab"]), "only the removed device leaves the list; the other stays");
check(await evaluate(hasText("Paired with 1 other device")), "the summary counts the device that's left");

// --- Library: per-book actions ------------------------------------------------------
await clickButton("Library", "aside");
check(await until("document.querySelector('.card')"), "library shows the book");
const openMenu = () => evaluate(`(() => {
  const c = document.querySelector('.card'); const r = c.getBoundingClientRect();
  c.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: r.x + 20, clientY: r.y + 20 }));
})()`);
await openMenu();
check(await until(hasText("Keep on this device only")), "book menu offers Keep on this device only");
check(await evaluate(hasText("Remove download")), "book menu offers Remove download");
await shot("04-book-menu");
await clickButton("Keep on this device only", "[role=menu]");
check(await until(hasText("on this device only?")), "keeping local explains the freeze");
await clickButton("Keep on this device", "[role=dialog]").catch(() => evaluate(`[...document.querySelectorAll('button')].find((b) => b.innerText.trim() === 'Keep on this device').click()`));
check(same(await lastCall("set_scope"), { kind: "book", id: "a".repeat(64), scope: "local" }), "sends set_scope {kind:book, scope:local}");
check(await until(`document.querySelector('.card [title="Kept on this device only"]')`), "cover shows the this-device-only badge");
await openMenu();
check(await until(hasText("Sync to my devices")), "local book offers Sync to my devices");
check(!(await evaluate(hasText("Remove download"))), "local book can't remove its only copy");
await evaluate("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");

// The other menu items act on the book too, after the menu has closed.
await openMenu();
check(await until(hasText("Edit info")), "book menu offers Edit info");
await clickButton("Edit info");
check(await until("document.querySelector('[role=dialog] #edit-form input')?.value === 'A Field Guide'"), "Edit info opens a dialog for that book");
// By name: the confirm above can still be fading out (dialogs share <body>, in opening order).
const EDIT = `[role=dialog][aria-label="Edit info"]`;
await clickButton("", `${EDIT} header`);
check(await until(`!document.querySelector(${J(EDIT)})`), "Edit info closes");
// Its parent {#if} drops the whole Dialog: the layer moved to <body> must go with it.
check(await until("!document.querySelector('body > .layer')"), "Edit info leaves no layer behind in <body>");
await openMenu();
await until(hasText("Edit info"));
await clickButton("Edit info");
await until("document.querySelector('[role=dialog] #edit-form')");
await evaluate("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");
check(await until("!document.querySelector('[role=dialog]') && !document.querySelector('body > .layer')"), "Edit info opens and closes again");

// --- Desktop sidebar: sections on top, Settings at the bottom ---------------------------
const side = await evaluate(`JSON.stringify((() => {
  const a = document.querySelector("aside.sidebar");
  const pos = (t) => { const b = [...a.querySelectorAll("button")].find((b) => b.innerText.trim().startsWith(t)); return b ? b.getBoundingClientRect().top : null; };
  return { feeds: pos("Feeds"), library: pos("Library"), settings: pos("Settings"), subs: a.querySelector(".heading")?.getBoundingClientRect().top ?? null,
           smart: ["All Articles", "Unread", "Starred"].filter((t) => [...a.querySelectorAll("button")].some((b) => b.innerText.trim().startsWith(t))),
           height: a.getBoundingClientRect().height };
})())`).then(JSON.parse);
check(side.feeds !== null && side.library !== null && side.feeds < side.library && side.library < side.subs, `sidebar: Feeds, then Library, above Subscriptions (${J(side)})`);
check(side.settings !== null && side.settings > side.height - 80, "sidebar: Settings sits at the bottom");
check(side.smart.length === 0, `sidebar: no All Articles / Unread / Starred entries (${side.smart.join(", ")})`);
await clickButton("Feeds", "aside");
check(await until("document.querySelector('.seg.tabs')?.offsetParent != null"), "sidebar Feeds opens the feed list with its Unread / All / Starred tabs");
await shot("04b-sidebar");
await clickButton("Settings", "aside");
await until(hasText("Pair a device"));

// --- Phone width ------------------------------------------------------------------------
await viewport(390, 844, true);
// The tab bar replaces the sidebar once the layout reacts to the new width.
check(await until("document.querySelector('nav.tabbar')"), "phone layout shows the tab bar");
await evaluate(`[...document.querySelectorAll('nav.tabbar button')].find((b) => b.innerText.includes('Settings')).click()`);
check(await until(hasText("Pair a device")), "settings reachable on a phone");
check(await evaluate("document.documentElement.scrollWidth <= window.innerWidth + 1"), "no horizontal scroll at 390px");
await shot("05-phone-settings");

// The pairing sheets fit a phone: the long key doesn't widen them, they cover the tab bar,
// and Settings' section-heading style doesn't leak into their titles.
const sheetProblems = (parts) => evaluate(`(() => {
  const d = document.querySelector("[role=dialog]");
  if (!d) return ["no dialog"];
  const out = [];
  const r = d.getBoundingClientRect();
  if (r.left < -1 || r.right > innerWidth + 1) out.push("sheet is " + Math.round(r.width) + "px wide on a " + innerWidth + "px screen");
  if (r.top < -1 || r.bottom > innerHeight + 1) out.push("sheet runs " + Math.round(r.bottom - innerHeight) + "px off the bottom");
  const tab = document.querySelector("nav.tabbar").getBoundingClientRect();
  if (document.elementFromPoint(tab.left + tab.width / 2, tab.top + tab.height / 2)?.closest("nav.tabbar")) out.push("tab bar draws over the sheet");
  if (getComputedStyle(d.querySelector("h2")).textTransform !== "none") out.push("title is styled as a Settings section heading");
  for (const sel of ${J(["button[aria-label=Close]"])}.concat(${J(parts)})) {
    const el = d.querySelector(sel);
    if (!el) { out.push(sel + " missing"); continue; }
    const b = el.getBoundingClientRect();
    if (b.left < 0 || b.top < 0 || b.right > innerWidth || b.bottom > innerHeight) out.push(sel + " is off screen");
    else if (!d.contains(document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2))) out.push(sel + " is covered");
  }
  return out;
})()`);
// On iOS the tab bar drew over sheets rendered inside the page whatever the z-indexes said, so
// sheets render in <body>, over everything. isolation: isolate on the scroller reproduces a
// stacking context like iOS's, so the covered checks below can't pass on z-index luck alone.
await evaluate(`document.head.insertAdjacentHTML("beforeend", "<style>.scroll { isolation: isolate; }</style>")`);
await clickButton("Pair a device");
check(await until("document.querySelector('[role=dialog] .qr svg')"), "phone: Pair a device shows the QR code");
check(await evaluate(`document.querySelector("[role=dialog]").closest(".layer").parentElement === document.body`), "phone: the sheet renders in <body>, outside the isolated scroller");
check(await evaluate(`getComputedStyle(document.querySelector("nav.tabbar")).visibility === "visible"`), "phone: the tab bar stays, under the sheet's scrim");
await sleep(400); // let the sheet finish sliding up
// Settings styles its page through .wrap; the sheet lives in <body>, so it needs its own.
check(await evaluate(`getComputedStyle(document.querySelector("[role=dialog] .hint")).fontSize === "13.5px"`), "phone: the sheet's hint keeps the Settings hint style");
check(await evaluate(`getComputedStyle(document.querySelector("[role=dialog] .ticket .btn.small")).fontSize === "13px"`), "phone: the sheet's Copy button keeps the small button style");
const pairSheet = await sheetProblems([".qr", ".hint", ".ticket code", ".ticket button", ".expiry"]);
check(pairSheet.length === 0, `phone: Pair a device fits the screen${pairSheet.length ? ": " + pairSheet.join("; ") : ""}`);
await shot("06-phone-pair-sheet");
// Landscape: shorter than the sheet, so it has to stay on screen and scroll. Toasts from the
// steps above sit over the top of the screen there, so dismiss them first.
await evaluate(`document.querySelectorAll(".toast button[aria-label=Dismiss]").forEach((b) => b.click())`);
await viewport(844, 390, true);
check(await until("!document.querySelector('.toast')"), "toasts dismissed");
const landscape = await sheetProblems([]);
check(landscape.length === 0, `phone landscape: Pair a device stays on screen${landscape.length ? ": " + landscape.join("; ") : ""}`);
check(await evaluate(`(() => { const b = document.querySelector("[role=dialog] .body"); return b.scrollHeight > b.clientHeight; })()`), "phone landscape: the sheet scrolls instead");
// Landscape: pull the sheet down to close it.
await cdp("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
await sleep(300);
let g = await grip();
await drag(g.x, g.y, 260);
check(await until("!document.querySelector('[role=dialog]')"), "phone landscape: pulling the sheet down closes it");
check(await until("window.__core.pairingOpen === false"), "and closing it that way stops advertising");
await viewport(390, 844, true);
await sleep(300);

// Drag up to full height, back down to its own height, then down again to close.
await clickButton("Pair a device");
await until("document.querySelector('[role=dialog] .qr svg')");
await sleep(400);
const before = await sheetBox();
g = await grip();
await drag(g.x, g.y, -300);
await sleep(400);
const full = await sheetBox();
check(full.expanded && full.top <= 1 && full.height >= 843, `phone: dragging the sheet up makes it full height (${J(before)} -> ${J(full)})`);
await shot("06b-phone-sheet-full");
g = await grip();
await drag(g.x, g.y, 90, 24); // slowly: a quick flick down from full height closes instead
await sleep(400);
const back = await sheetBox();
check(back && !back.expanded && Math.abs(back.height - before.height) < 2, `phone: a short pull down from full height goes back to the sheet's own height (${J(back)})`);
g = await grip();
await drag(g.x, g.y, 40);
await sleep(400);
check(!!(await sheetBox()), "phone: a short pull down springs back instead of closing");
const rest = await sheetBox();
check(Math.abs(rest.top - before.top) < 2, `phone: and the sheet settles where it was (${J(rest)})`);
// A second finger mid-drag: when both lift, the sheet settles instead of sticking.
g = await grip();
await cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: g.x, y: g.y, id: 1 }] });
for (let i = 1; i <= 6; i++) { await cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: g.x, y: g.y + i * 10, id: 1 }] }); await sleep(30); }
check(await engaged(), "phone: (the drag is under way before the second finger lands)");
await cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: g.x, y: g.y + 60, id: 1 }, { x: g.x + 120, y: g.y + 200, id: 2 }] });
await sleep(30);
await cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
await sleep(400);
const settled = await evaluate(`JSON.stringify((() => { const d = document.querySelector("[role=dialog]"); return d && { dragging: d.classList.contains("dragging"), transform: d.style.transform, top: Math.round(d.getBoundingClientRect().top) }; })())`).then(JSON.parse);
check(settled && !settled.dragging && !settled.transform && Math.abs(settled.top - before.top) < 2, `phone: a second finger mid-drag doesn't leave the sheet stuck (${J(settled)})`);
// Held still before letting go: no flick, so a short pull springs back.
g = await grip();
await cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: g.x, y: g.y }] });
for (let i = 1; i <= 3; i++) { await cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: g.x, y: g.y + i * 12 }] }); await sleep(8); }
await sleep(300);
await cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
await sleep(400);
check(!!(await sheetBox()), "phone: a quick pull held still before letting go springs back");
// The element under the finger goes away mid-drag (a pairing request swaps the QR view for the
// code): the release still settles the sheet.
const hint = await evaluate(`JSON.stringify((() => { const r = document.querySelector("[role=dialog] .invite .hint").getBoundingClientRect(); return { x: r.left + 30, y: r.top + 8 }; })())`).then(JSON.parse);
await cdp("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: hint.x, y: hint.y, id: 5 }] });
for (let i = 1; i <= 6; i++) { await cdp("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: hint.x, y: hint.y + i * 10, id: 5 }] }); await sleep(30); }
check(await engaged(), "phone: (a pull down from the body at its top moves the sheet)");
await evaluate("window.__hostRequest()");
await until(hasText("482 913"));
await cdp("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
await sleep(400);
const swapped = await evaluate(`JSON.stringify((() => { const d = document.querySelector("[role=dialog]"); return d && { dragging: d.classList.contains("dragging"), transform: d.style.transform }; })())`).then(JSON.parse);
check(swapped && !swapped.dragging && !swapped.transform, `phone: the sheet settles when the touched element is replaced mid-drag (${J(swapped)})`);
await clickButton("Doesn't match");
await until("document.querySelector('[role=dialog] .qr svg')");
await sleep(400);
g = await grip();
await drag(g.x, g.y, 400);
check(await until("!document.querySelector('[role=dialog]')"), "phone: a long pull down closes the sheet");
check(await until("!document.querySelector('body > .layer')"), "phone: no layer left behind after a swipe close");

// Reopened after a swipe close, the sheet starts at its own height again.
await clickButton("Pair a device");
await until("document.querySelector('[role=dialog] .qr svg')");
await sleep(400);
const again = await sheetBox();
check(!again.expanded && Math.abs(again.top - before.top) < 2, `phone: reopened, the sheet is back at its own height (${J(again)})`);
// Reopened while it is still sliding away after a swipe: it comes back to rest, not offset.
g = await grip();
await drag(g.x, g.y, 400);
await sleep(60);
await clickButton("Pair a device");
// It slides up to rest: never back down on the way, and no snap at the end.
const tops = [];
for (let i = 0; i < 14; i++) { const b = await sheetBox(); if (b) tops.push(Math.round(b.top)); await sleep(40); }
await sleep(300);
const resumed = await sheetBox();
const steady = tops.slice(1).every((t, i) => t <= tops[i] + 1);
check(resumed && Math.abs(resumed.top - before.top) < 2 && steady, `phone: reopened mid-close, the sheet slides up to rest without dipping or snapping (${tops.join(" ")} -> ${resumed && Math.round(resumed.top)})`);
// Closed again with the X: it slides away from where it rests, not from the old swipe offset.
await clickButton("", "[role=dialog] header");
// Svelte starts the slide-out a moment after the click (a zero-length delay animation first).
const outro = `document.querySelector("[role=dialog]")?.getAnimations().find((a) => a.effect.getKeyframes().some((k) => k.transform))`;
await until(outro, 1000);
const outFrom = await evaluate(`(() => {
  const a = ${outro};
  const m = a && /([-0-9.]+)px[)]*$/.exec(String(a.effect.getKeyframes()[0].transform));
  return m ? Number(m[1]) : null;
})()`);
check(outFrom !== null && Math.abs(outFrom) < 1, `phone: closing after that starts from rest, not the earlier swipe (starts at +${outFrom}px)`);
await until("!document.querySelector('[role=dialog]')");
await clickButton("Pair a device");
await until("document.querySelector('[role=dialog] .qr svg')");
await sleep(400);
await clickButton("", "[role=dialog] header");
check(await until("!document.querySelector('[role=dialog]')"), "phone: Pair a device closes");

await clickButton("Join a device");
await clickButton("Use a QR code or pairing key instead");
await type("#join-form textarea", "lectern1:" + "eyJhZGRyIjp7fSwidG9rZW4iOiJ0In0".repeat(16));
await sleep(400);
const joinSheet = await sheetProblems(["textarea", "footer .btn-primary"]);
check(joinSheet.length === 0, `phone: Join a device fits the screen${joinSheet.length ? ": " + joinSheet.join("; ") : ""}`);
await shot("07-phone-join-sheet");
await clickButton("Cancel", "[role=dialog]");
check(await until("!document.querySelector('[role=dialog]')"), "phone: Join a device closes");

check(errors.length === 0, `no uncaught page errors${errors.length ? ": " + errors.join(" | ") : ""}`);

console.log(`\nScreenshots: ${shots}`);
ws.close(); chrome.kill(); http.close();
if (failures) { console.log(`${failures} check(s) failed`); process.exit(1); }
