# Browser end-to-end checks

Drive the client's UI in headless Chromium over the DevTools protocol, the way a
real webview does. They catch problems the Rust tests and the unit tests can't
see, such as a control that no longer calls the core.

`run.sh` is what `scripts/pipeline.sh` (pre-push) and the `browser` job in
`.github/workflows/e2e.yml` both call. It needs only the client build
(`pnpm -C apps/client build`).

```sh
scripts/e2e/run.sh
mise run test:ui            # builds the client first
```

Needs `chromium` on PATH (or `LECTERN_E2E_CHROMIUM=<browser binary>`; CI uses
`google-chrome`) and Node 22+. Screenshots go to `LECTERN_E2E_SHOTS` if set.

- `devices-ui.mjs`: the client's Devices / What syncs settings and per-book sync
  actions, against the built frontend with a fake Rust core that checks every
  command and argument. Pairing, the paired-device list (path badges), rename, bad
  and good pairing codes, network modes, categories, default scope, download
  policy, removing a device, "Keep on this device only", phone width.
