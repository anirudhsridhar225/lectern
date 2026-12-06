// Hosted pages in a real browser: password sign-in, consent, reset, deletion. Against
// the running server (localhost:8787) and Mailpit (localhost:8025).
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createHash, randomBytes } from "node:crypto";

// Server under test; the pipeline runs its own on another port.
const B = process.env.LECTERN_E2E_URL ?? "http://localhost:8787";
const linkRe = (path) => new RegExp(`${B.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")}/${path}\\?token=[\\w-]+`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const b64u = (buf) => buf.toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
let failures = 0;
const check = (ok, msg) => { console.log(`${ok ? "PASS" : "FAIL"}  ${msg}`); if (!ok) failures++; };

// --- Loopback "app" that receives the redirect --------------------------------
let gotCallback;
const callback = new Promise((r) => (gotCallback = r));
const app = createServer((req, res) => { res.end("ok"); gotCallback(new URL(req.url, "http://127.0.0.1")); });
await new Promise((r) => app.listen(0, "127.0.0.1", r));
const REDIRECT = `http://127.0.0.1:${app.address().port}/callback`;

// --- Chromium + CDP ------------------------------------------------------------
const port = 9334;
const chrome = spawn(process.env.LECTERN_E2E_CHROMIUM || "chromium", ["--headless=new", "--disable-extensions", `--remote-debugging-port=${port}`, `--user-data-dir=${mkdtempSync(join(tmpdir(), "pk-"))}`, "--no-first-run", "about:blank"], { stdio: "ignore" });
let targets;
for (let i = 0; i < 50; i++) { try { targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json(); break; } catch { await sleep(200); } }
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const pending = new Map(); const listeners = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { const { res, rej } = pending.get(msg.id); pending.delete(msg.id); msg.error ? rej(new Error(msg.error.message)) : res(msg.result); }
  // Iterate a copy: listeners remove themselves, and splicing mid-forEach skips the next one.
  else [...listeners].forEach((l) => l(msg));
};
const cdp = (method, params = {}) => new Promise((res, rej) => { const i = ++id; pending.set(i, { res, rej }); ws.send(JSON.stringify({ id: i, method, params })); });
const evaluate = async (expr) => (await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true })).result.value;
// Rejects after 15s so a missing load event fails the check instead of hanging the run.
const waitLoad = (ms = 15000) => new Promise((res, rej) => {
  const done = () => { clearTimeout(t); const i = listeners.indexOf(l); if (i >= 0) listeners.splice(i, 1); };
  const l = (m) => { if (m.method === "Page.loadEventFired") { done(); res(); } };
  const t = setTimeout(() => { done(); rej(new Error(`no page load within ${ms}ms`)); }, ms);
  listeners.push(l);
});
// Start waiting before acting (so a fast load isn't missed); if the action throws,
// drop the wait so its later timeout isn't an unhandled rejection.
const acting = async (action) => { const p = waitLoad(); try { await action(); } catch (e) { p.catch(() => {}); throw e; } await p; };
const goto = (url) => acting(() => cdp("Page.navigate", { url }));
const click = (sel) => acting(() => evaluate(`document.querySelector(${JSON.stringify(sel)}).click()`));

await cdp("Page.enable");
await cdp("Runtime.enable");
// Answer the "name this passkey" prompt.
listeners.push((m) => { if (m.method === "Page.javascriptDialogOpening") cdp("Page.handleJavaScriptDialog", { accept: true, promptText: "Test laptop key" }); });

const mail = async (to, subjectPart) => {
  for (let i = 0; i < 20; i++) {
    const s = await (await fetch(`http://localhost:8025/api/v1/search?query=to:${to}`)).json();
    for (const m of s.messages || []) if (m.Subject.includes(subjectPart)) return (await (await fetch(`http://localhost:8025/api/v1/message/${m.ID}`)).json()).Text;
    await sleep(250);
  }
  throw new Error(`no "${subjectPart}" email for ${to}`);
};
const text = () => evaluate("document.body.innerText");
const fill = (form, values) => evaluate(`(() => { const f = document.querySelector(${JSON.stringify(form)}); for (const [k, v] of Object.entries(${JSON.stringify(values)})) f.elements[k].value = v; })()`);
const pkce = () => { const v = b64u(randomBytes(32)); return { v, c: b64u(createHash("sha256").update(v).digest()) }; };
const authorizeUrl = (c, state, device) => `${B}/oauth/authorize?` + new URLSearchParams({ response_type: "code", client_id: "lectern", redirect_uri: REDIRECT, code_challenge: c, code_challenge_method: "S256", state, device_name: device });
let nextCallback = () => { let r; const p = new Promise((res) => (r = res)); gotCallback = r; return p; };
const exchange = async (code, v) => (await fetch(`${B}/oauth/token`, { method: "POST", body: new URLSearchParams({ grant_type: "authorization_code", code, code_verifier: v, redirect_uri: REDIRECT, client_id: "lectern" }) })).json();

const email = `forms-${Date.now()}@example.com`;
const PW = "correct horse battery";

// Sign up from an app sign-in, confirm, land back in the app.
let k = pkce(); let cb = nextCallback();
await goto(authorizeUrl(k.c, "s1", "Forms laptop"));
check((await text()).includes("to use Lectern on Forms laptop"), "login page names the device");
await click('a[href="/signup"]');
await fill('form[action="/signup"]', { email, password: "short" });
// browser-side minlength blocks a short password; bypass to check the server message too
await evaluate(`document.querySelector('form[action="/signup"] input[name=password]').removeAttribute("minlength")`);
await click('form[action="/signup"] button[type=submit]');
check((await text()).includes("at least 10 characters"), "server rejects short password with a message");
await fill('form[action="/signup"]', { email, password: PW, name: "Forms Tester" });
await click('form[action="/signup"] button[type=submit]');
check((await text()).includes("Check your email"), "sign-up form posts");
const verify = (await mail(email, "Confirm")).match(linkRe("verify"))[0];
await cdp("Page.navigate", { url: verify });
let got = await Promise.race([cb, sleep(8000).then(() => null)]); await sleep(300); await sleep(300);
check(got?.searchParams.get("state") === "s1", "confirming the email returns to the app");
let t = await exchange(got.searchParams.get("code"), k.v);
check(t.user?.display_name === "Forms Tester", "token carries the display name");

// Same browser, second device: consent page, then "use a different account" -> login form.
k = pkce(); cb = nextCallback();
await goto(authorizeUrl(k.c, "s2", "Phone"));
check((await text()).includes("Sign in on Phone?"), "consent page for an already signed-in browser");
await click('button[value="switch"]');
check((await evaluate("location.pathname")) === "/login", "“Use a different account” goes to the login form");
await fill('form[action="/login"]', { email, password: "wrong password!!" });
await click('form[action="/login"] button[type=submit]');
check((await text()).includes("don't match"), "wrong password message");
await fill('form[action="/login"]', { email, password: PW });
await evaluate(`document.querySelector('form[action="/login"] button[type=submit]').click()`);
got = await Promise.race([cb, sleep(8000).then(() => null)]); await sleep(300);
check(got?.searchParams.get("state") === "s2", "password sign-in returns to the app");
const phone = await exchange(got.searchParams.get("code"), k.v);

// Deny on consent.
k = pkce(); cb = nextCallback();
await goto(authorizeUrl(k.c, "s3", "Tablet"));
await evaluate(`document.querySelector('button[value="deny"]').click()`);

got = await Promise.race([cb, sleep(8000).then(() => null)]); await sleep(300);
check(got?.searchParams.get("error") === "access_denied", "Cancel on consent returns access_denied");

// Forgot / reset password in the browser.
await goto(`${B}/forgot`);
await fill('form[action="/forgot"]', { email });
await click('form[action="/forgot"] button[type=submit]');
check((await text()).includes("Check your email"), "forgot-password form posts");
const reset = (await mail(email, "Reset")).match(linkRe("reset"))[0];
await goto(reset);
await fill('form[action="/reset"]', { password: "a whole new password" });
await click('form[action="/reset"] button[type=submit]');
check((await evaluate("location.pathname")) === "/account", "reset form signs in and opens /account");
const meAfter = await fetch(`${B}/v1/me`, { headers: { authorization: `Bearer ${phone.access_token}` } });
check(meAfter.status === 401, "password reset signed out the app sessions");

// Delete the account in the browser.
await goto(`${B}/account`);
await click('a[href="/account/delete"]');
await fill('form[action="/account/delete"]', { confirm: "DELETE" });
await click('form[action="/account/delete"] button[type=submit]');
check((await text()).includes("Account deleted"), "delete-account form works");
await goto(`${B}/login`);
await fill('form[action="/login"]', { email, password: "a whole new password" });
await click('form[action="/login"] button[type=submit]');
check((await text()).includes("don't match"), "deleted account can't sign in");

// Pages render in a narrow (phone) viewport without horizontal scroll.
await cdp("Emulation.setDeviceMetricsOverride", { width: 360, height: 740, deviceScaleFactor: 2, mobile: true });
for (const p of ["/login", "/signup", "/forgot"]) {
  await goto(B + p);
  check(await evaluate("document.documentElement.scrollWidth <= window.innerWidth"), `${p} fits a 360px screen`);
}
const shot = await cdp("Page.captureScreenshot", { format: "png" });
const shotsDir = process.env.LECTERN_E2E_SHOTS ?? tmpdir();
const fs = await import("node:fs");
fs.mkdirSync(shotsDir, { recursive: true });
fs.writeFileSync(join(shotsDir, "lectern-login-mobile.png"), Buffer.from(shot.data, "base64"));

ws.close(); chrome.kill(); app.close();
console.log(failures ? `\n${failures} FAILED` : "\nall browser form checks passed");
process.exit(failures ? 1 : 0);
