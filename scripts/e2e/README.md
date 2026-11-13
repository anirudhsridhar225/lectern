# Browser end-to-end checks

Drive the server's hosted pages in headless Chromium over the DevTools protocol,
the way a real user's browser does (cookies, `Sec-Fetch-*`/`Origin` headers,
WebAuthn). They catch problems the in-process Rust tests can't, such as a
browser rejecting a form post.

Needs: the dev stack and server running (`mise run db:up`, `mise run dev:server`),
`chromium` on PATH, Node 22+.

```sh
mise run test:browser       # or: node scripts/e2e/hosted-pages.mjs && node scripts/e2e/passkeys.mjs
```

- `hosted-pages.mjs`: sign-up + email confirmation (via Mailpit), app sign-in
  redirect, consent / switch account / cancel, wrong password, forgot + reset,
  account deletion, phone-width layout.
- `devices-ui.mjs`: the client's Devices / What syncs settings and per-book sync
  actions, against the built frontend with a fake Rust core that checks every
  command and argument. Pairing, the paired-device list (path badges), rename, bad
  and good pairing codes, network modes, categories, default scope, download
  policy, removing a device, "Keep on this device only", phone width. Needs only
  `pnpm -C apps/client build`; no server.
- `passkeys.mjs`: add a passkey with a virtual authenticator, sign the app in
  with only the passkey, remove it.
