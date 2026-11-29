// Passkey end-to-end: headless Chromium + CDP virtual authenticator against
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
const port = 9333;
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
await cdp("WebAuthn.enable");
const { authenticatorId } = await cdp("WebAuthn.addVirtualAuthenticator", { options: {
  protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
} });

// --- 1. Create a password account in the browser --------------------------------
const email = `pk-${Date.now()}@example.com`;
await goto(`${B}/signup`);
await evaluate(`(() => { const f = document.querySelector('form[action="/signup"]'); f.email.value = ${JSON.stringify(email)}; f.password.value = "correct horse battery"; })()`);
await click('form[action="/signup"] button[type=submit]');
{ const t = await evaluate("document.title + ' | ' + document.body.innerText.slice(0,300)"); check(t.includes("Check your email"), "sign-up page submits: " + t); }
await sleep(500);
const search = await (await fetch(`http://localhost:8025/api/v1/search?query=to:${email}`)).json();
const msg = await (await fetch(`http://localhost:8025/api/v1/message/${search.messages[0].ID}`)).json();
const link = msg.Text.match(linkRe("verify"))[0];
await goto(link);
check((await evaluate("location.pathname")) === "/account", "verify link signs the browser in and opens /account");

// --- 2. Register a passkey ------------------------------------------------------
check(!(await evaluate("document.querySelector('[data-passkey-register]').hidden")), "“Add a passkey” button shown");
await acting(() => evaluate("document.querySelector('[data-passkey-register]').click()"));
const creds = (await cdp("WebAuthn.getCredentials", { authenticatorId })).credentials;
check(creds.length === 1 && creds[0].isResidentCredential, "authenticator holds one discoverable credential");
check((await evaluate("document.body.innerText")).includes("Test laptop key"), "account page lists the new passkey by name");

// --- 3. Sign out of the browser, then the app signs in with only the passkey ----
await click('form[action="/logout"] button');
check((await evaluate("location.pathname")) === "/login", "signed out of the browser");

const verifier = b64u(randomBytes(32));
const challenge = b64u(createHash("sha256").update(verifier).digest());
const authz = `${B}/oauth/authorize?` + new URLSearchParams({ response_type: "code", client_id: "lectern", redirect_uri: REDIRECT, code_challenge: challenge, code_challenge_method: "S256", state: "pk-state", device_name: "Passkey test" });
await goto(authz);
check(!(await evaluate("document.querySelector('[data-passkey-login]').hidden")), "login page shows “Sign in with a passkey”");
await evaluate("document.querySelector('[data-passkey-login]').click()");
const cb = await Promise.race([callback, sleep(10000).then(() => null)]);
check(cb && cb.searchParams.get("state") === "pk-state" && cb.searchParams.get("code"), "passkey sign-in redirects to the app with a code");

const tok = await (await fetch(`${B}/oauth/token`, { method: "POST", body: new URLSearchParams({ grant_type: "authorization_code", code: cb.searchParams.get("code"), code_verifier: verifier, redirect_uri: REDIRECT, client_id: "lectern" }) })).json();
check(tok.user?.email === email, `app token belongs to ${email}`);
const me = await (await fetch(`${B}/v1/me`, { headers: { authorization: `Bearer ${tok.access_token}` } })).json();
check(me.email === email, "/v1/me works with the passkey-issued token");

// --- 4. Second passkey sign-in (signature counter persisted) and removal -------
await click('form[action="/logout"] button').catch(() => {});
await goto(`${B}/logout`).catch(() => {});
await cdp("Network.clearBrowserCookies").catch(async () => { await cdp("Network.enable"); await cdp("Network.clearBrowserCookies"); });
await goto(`${B}/login`);
await acting(() => evaluate("document.querySelector('[data-passkey-login]').click()"));
check((await evaluate("location.pathname")) === "/account", "second passkey sign-in (no app waiting) lands on /account");
check((await evaluate("document.body.innerText")).match(/last used \w{3} \d/) !== null, "passkey shows a last-used date");
await click('form[action^="/passkey/"] button');
check(!(await evaluate("document.body.innerText")).includes("Test laptop key"), "passkey removed from account");
await click('form[action="/logout"] button');
await evaluate("document.querySelector('[data-passkey-login]').click()");
await sleep(1500);
check((await evaluate("document.querySelector('[data-passkey-error]').textContent")).includes("recognized"), "removed passkey can no longer sign in");

ws.close(); chrome.kill(); app.close();
console.log(failures ? `\n${failures} FAILED` : "\nall passkey checks passed");
process.exit(failures ? 1 : 0);
