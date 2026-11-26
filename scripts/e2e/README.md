# Browser end-to-end checks

Drive the server's hosted pages in headless Chromium over the DevTools protocol,
the way a real user's browser does (cookies, `Sec-Fetch-*`/`Origin` headers,
WebAuthn). They catch problems the in-process Rust tests can't, such as a
browser rejecting a form post.

`run.sh` runs all three, the server ones against a server built from the
checkout on a free port. It is what `scripts/pipeline.sh` (pre-push) and the `browser` job in
`.github/workflows/e2e.yml` both call. It needs the dev stack (`mise run db:up`)
and the client build (`pnpm -C apps/client build`), not a running server.

```sh
scripts/e2e/run.sh          # all three, own server
mise run test:browser       # hosted-pages + passkeys against a running dev server
```

Needs `chromium` on PATH (or `LECTERN_E2E_CHROMIUM=<browser binary>`; CI uses
`google-chrome`) and Node 22+. Screenshots go to `LECTERN_E2E_SHOTS` if set.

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
