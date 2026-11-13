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
- `passkeys.mjs`: add a passkey with a virtual authenticator, sign the app in
  with only the passkey, remove it.
