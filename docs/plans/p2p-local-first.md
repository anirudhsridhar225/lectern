# Plan: local-first P2P sync (no accounts)

Status: **approved 2026-11-10**, **scope cut 2026-11-15** (see below) · Integration branch: `p2p`

## Scope (decided 2026-11-15)

The user narrowed what P2P has to do:

> Import a book on one device and read it. When I want it on another device, sync over the
> same Wi-Fi or LAN, and the book and its metadata (progress, annotations) show up there.

From that:
- **LAN only.** No relays (public or custom), no n0 address lookup, no "Internet" setting.
- **Sync when the user asks.** Devices stay unsynced until the user taps Sync. No periodic
  or on-change background sync.
- **No accounts, no contacts, no shared shelves.** Phase 4 is dropped. Accounts leave the
  client (3d) and the server crate goes after that.
- **No `lectern-node`.** Phase 3c is dropped: there's no always-on peer to sync through.
- **Pairing:** compare a 6-digit code on both screens (Bluetooth-style), or scan the QR
  code / paste the key (built in 3b, below).

Sections 2–3 below describe the original, broader design. Where they talk about relays,
auto-sync, `lectern-node` or contacts, this scope overrides them.

## 1. Why there's no sign-in prompt today

That's intentional. The app is already local-first: SQLite + files on the device, and
`lib/sync.ts::syncNow()` returns `null` unless the user signed in under
**Settings → Account & sync**. Accounts only exist to reach the sync server. If this plan
goes ahead, accounts go away entirely, so a sign-in gate would be the wrong fix. The
first-run screen becomes an optional **"Pair another device"** card in the Library/Feeds
empty states instead.

## 2. Vetting the idea

### What makes it feasible: the data model is already P2P-shaped
- Every syncable thing is a `Record {kind, id, updated_at, device_id, deleted, data}`
  merged **last-writer-wins** with a `device_id` tie-break (`crates/proto`). That merge is
  commutative and idempotent, so any order of exchange between any peers converges. That
  is the property gossip sync needs.
- Book files are **content-addressed** (id = sha256), so any peer holding a file can
  serve it and the receiver can verify it. No trust in the sender is needed.
- The server today is a relay with auth (`/v1/sync`, `/v1/blobs`). Nothing in it is
  conceptually server-only.

### Transport: Bluetooth is a poor primary channel
| | Bluetooth LE | **iroh (QUIC, dial-by-key)** |
|---|---|---|
| Throughput | ~20–60 KB/s on iOS in practice: a 30 MB PDF takes 10–25 min | LAN/Wi-Fi speed; direct over the internet via hole-punching |
| iOS background | Scanning throttled, L2CAP dies when the app suspends | Same suspension limits, but transfers finish in seconds, not minutes |
| Tauri support | Community plugins only (`tauri-plugin-blec`, 0.x); no Classic BT on iOS | Plain Rust crate inside the existing `src-tauri` core; no bindings needed |
| Works with no internet | Yes | Yes, same LAN (local discovery) |
| Works across networks | No (range ~10 m) | Yes, direct, or via an encrypted relay when NAT blocks it |
| Maturity | — | iroh **1.0** stable (Jun 2026, now 1.1), wire-compat guaranteed within v1 |

**Recommendation:** use iroh as the transport. Don't build Bluetooth. Revisit BLE later
only as a "nearby device" discovery hint, never for moving files.

### Real trade-offs to accept
1. **No always-on peer.** Two devices sync only when both are online at the same
   time. Mitigation: changes relay transitively (A↔B, then B↔C), and an optional headless
   **`lectern-node`** (today's server crate, minus Postgres and accounts) can run on a
   NAS/VPS as an always-on peer. It's just another paired device.
2. **Relays.** Across NATs iroh may relay through n0's public relays (end-to-end
   encrypted, no account, rate-limited). Settings: LAN discovery and internet relays are separate toggles, both on by default; see Decisions. Relay choices: *Public relays* / *Custom
   relay URL* (self-host `iroh-relay`) / *Off* (LAN only).
3. **Clock skew** already affects LWW today. Unchanged, but a hybrid logical clock is a
   cheap later fix.
4. **iOS local discovery** needs `NSLocalNetworkUsageDescription`, and multicast needs an
   Apple-approved entitlement. Pairing via QR ticket (which carries addresses + relay)
   avoids depending on mDNS.
5. **iroh-blobs / iroh-docs are still pre-1.0.** Only core `iroh` 1.x is a dependency. The
   sync and blob protocols are our own and small (below).
6. **Dropping the server deletes a lot of finished work** (accounts, passkeys, OAuth,
   hosted pages, Postgres). Proposal: keep it on `main` until P2P reaches parity, then
   remove it in a separate PR.

## 3. Design

### Identity and trust
- Each install has an iroh **ed25519 keypair** (the NodeId). Whoever holds the private key
  *is* this device to its peers, so it lives in the OS secret store, never in `lectern.db`
  (`src-tauri/src/secrets.rs`; the sync-server refresh token moved there too). iroh needs
  the raw key in-process, so hardware-bound keys aren't an option.
  - **Linux:** Secret Service only. If no keyring is running, the app shows a blocking
    screen until one is (decided 2026-11-13). There is no database fallback.
  - **macOS / Windows:** OS keychain, with the database as a fallback if the keychain refuses.
  - **iOS:** Keychain with `AfterFirstUnlockThisDeviceOnly`, so the key isn't restored
    onto another device from a backup.
  - **Android:** app database for now; phase 3 encrypts it with an Android Keystore key.
  - Values that older builds wrote to the database move into the store on first read.
- **Library group** = "my devices". It has a random 32-byte group id + group secret.
  Pairing: device A shows a QR code / copyable ticket `{group secret, A's NodeId + addrs}`;
  B scans it, connects, proves possession of the secret, and both add each other to
  `peers(node_id, name, group, added_at, revoked)`. Peer lists are themselves synced
  records, so pairing one device propagates to all of them.
- Connections from NodeIds outside `peers` are rejected at the ALPN handler.
- Revoke = a synced `peer` record with `deleted=1` (until 2026-11-26; Remove is now
  local to two devices, see below). Rotating the group secret is a follow-up.
- **Changed 2026-11-20 (#44):** revocation is one-way under sync. Each revocation adds a
  random nonce to the peer record's `revoked` set; pairing again copies every nonce the
  device knows into `cleared`; both merge by union, and a device is revoked while some
  revocation isn't cleared. Timestamps and arrival order don't decide it, so a
  far-future record (or a fast clock) can't undo a revocation, and repeated
  revoke/re-pair cycles converge. A device is never sent the record about itself and a
  peer's records about itself are dropped, so the revoked device can't learn or forge a
  nonce. Tombstones from before nonces get a deterministic `legacy:` nonce. Revoking and
  pairing poke every peer so the change lands right away. Not covered: anything a
  malicious device did while it was still trusted (e.g. pairing a second identity).
- **Changed 2026-11-26:** Remove unpairs only the two devices involved. When A removes
  B, A sets a local flag (`peer_state.removed_by_me`): it stops listing, dialing and
  trusting B, and nothing is synced, so every other device keeps B. A pokes B; B's pull
  back is refused with QUIC close code 2 ("removed"), and B sets its own local flag
  (`removed_me`) and drops A (an offline B hears at its next sync). Their changes may
  still reach each other through a third device. Neither passes the other's live `peer`
  record on any more, so a device paired with one of them later doesn't inherit a device
  that would refuse it; devices paired with both still pass it on, and a tombstone (an
  older version's revocation) is passed on regardless. That holds for the removed device
  only once it has heard: one that was offline keeps vouching for its remover until its
  next sync. Pairing the two again clears both flags and logs their records again. The
  flags are local, so a reinstall that keeps its key but loses its database forgets a
  removal it made or heard of. Accepted limits: a device that hadn't yet pulled B's
  record when A removed B doesn't learn of B from A (B lists it but is refused as "not
  paired" until both sync with a device that knows both, or they pair); and A also
  withholds B's live record when it carries the clearing of an older version's
  revocation, which only delays that clearing for devices that sync through A alone. The
  nonce-based revocation above stays only so tombstones written by older versions are
  still honoured; this version no longer writes them.

- **Changed during phase 1 (2026-11-13):** the ticket carries a **one-time invite token**
  (10-minute expiry, single use, kept only in memory) instead of a long-lived group secret.
  The group is defined by the synced `peers` list alone, so a leaked ticket can't be reused.
  Peer records also carry the peer's last known address as a dialing hint, so devices that
  learn about a peer second-hand can reach it without mDNS or relays.

### Sharing with other people (separate from device sync)
- **Contacts** = NodeIds you've exchanged tickets with. They are never in your group.
- **Send a book**: offer `{book record, sha256}` → recipient accepts → pulls the blob
  from you (or from any peer that has it). Progress/annotations stay private.
- **Shared shelves** (phase 4): a second group whose records are only `book` kinds +
  blobs, with its own secret, so N people can share N files with no central limit.

### Selective sync: what stays, what syncs (added 2026-11-13)

The user picks what leaves the device at three levels. Each level narrows the one above it.

**1. Categories (per device, Settings → Devices → "Sync from this device")**
| Category | Record kinds | Default |
|---|---|---|
| Feeds & folders | `feed` | on |
| Read / starred state | `article_state` | on |
| Library (book list + metadata) | `book` | on |
| Reading progress | `book_progress` | on |

Turning a category off stops this device sending **and** accepting that kind. Turning it
back on resets every peer cursor to 0 and re-pulls. LWW is idempotent, so a full re-pull
is safe, just slower. These settings are per device, not group-wide: a phone can follow
feeds only while the laptop syncs everything.

**2. Items: "Keep on this device only" (per feed / per book)**
- New column `scope TEXT NOT NULL DEFAULT 'synced'` (`'synced' | 'local'`) on `feeds` and
  `books`. Children inherit it: `article_state` follows its feed, and `book_progress` and
  the book file follow their book.
- `local` items never enter the outbound changelog, are never served over
  `lectern/blob/1`, and are never forwarded transitively.
- **synced → local:** the item stops syncing from now on. Copies already on other devices
  stay as they are, frozen. Lectern never deletes them for you: to remove one, delete it
  on that device. (Decided 2026-11-13.)
- **local → synced:** the item gets a fresh changelog seq, so peers pull it on their next sync.
- The scope itself is local state. It is never sent, so another device can't make your
  item public or private.
- Default for new items: `synced`. A per-device setting, "New books/feeds default to…",
  can flip it (for a work laptop, for example).

**3. Book files (per device: what stays on disk)**
Metadata and progress sync independently of the file. Setting "Download book files":
*Automatically* / *When opened* (default on mobile) / *Never*. Per book: **Remove
download** frees space but keeps the book in the library (`books.local=0`), and opening
it fetches it again from any peer that has it. **Keep downloaded** pins the file.

**Enforcement point:** filtering happens on the **sending** side (the device answering a
pull) using its own categories and scopes. The puller also sends its accepted kinds in the
request, so nothing it would drop goes over the wire. The receiver re-checks its own
category settings before `apply`, as defence in depth.

### Wire protocols (ALPNs over iroh, length-prefixed postcard/JSON)
- `lectern/sync/1`: pull-based. Each device keeps a local append-only `changelog(seq,
  kind, id)` that gets a new `seq` whenever a record is created locally **or** a remote
  record wins LWW. A peer asks "records with seq > my cursor for you". The cursor is
  stored per peer, and records are the existing `Record` type, unchanged. Transitive
  relay works because forwarded records also get local seqs.
- `lectern/blob/1`: `GET sha256` → stream bytes. The receiver hashes while writing to a
  temp file and renames on match. Resumable via byte offset.
  - **As built (phase 2):** the request is `{id, offset, head}`; the reply is a
    length-prefixed JSON header (`Ok {size}` / `NotFound`) followed by raw bytes. The
    partial file is `books/.partial/<id>.part`. A hash mismatch discards it, retries that
    peer once from byte 0 (the bad bytes may have been in an earlier partial), then moves
    on to the next peer. Peers are tried most recently seen first. Only paired devices
    get files, and only for synced, non-deleted books held locally, with the Library
    category on. `book_file` tries peers first, then the server, and now verifies the
    server's bytes too. **Remove download** refuses unless another device or the server
    confirms it has the file, and never applies to "this device only" books.
- Triggers: on app foreground, on local change (existing 3 s debounce), on peer
  discovered, and every 5 min while open. Mobile syncs in the foreground only.

### Code changes (client)
- New `src-tauri/src/p2p/{mod,endpoint,pairing,sync_proto,blob_proto}.rs`. `sync.rs`'s
  `collect_changes` / `apply` / `clear_dirty` are reused almost as-is; the HTTP calls are
  swapped for the protocol.
- `db.rs`: add `changelog`, `peers`, `peer_cursors` tables (additive migration).
- Remove `auth.rs` and the OAuth/deep-link plumbing once P2P lands (phase 3).
- UI: Settings → **Devices** (this device's name, paired devices with last-seen, Pair /
  Revoke, relay mode), and a **Share** action on `BookMenu`.

## 4. Phases (each = own worktree/branch, e2e-tested before PR)
| # | Scope | E2E gate |
|---|---|---|
| 0 | Tooling: rustfmt + one formatting-only commit, lefthook hooks, local test pipeline, board tasks | hooks fire and block a bad commit; `mise run test` green |
| 1 | iroh endpoint + pairing + `lectern/sync/1` (records only) + selective-sync data model & filtering (scope column, category settings, cursor reset) | 2 headless instances in one test process pair and converge on add/edit/delete/progress across 3 nodes (A→B→C relay); a `local` book/feed and a disabled category never reach B or C; flipping back to synced/enabled converges |
| 2 | `lectern/blob/1` + book download on open | 50 MB file transfers and verifies; tampered bytes rejected; resume after kill |
| 3 | UI (Devices, QR pairing, sync categories, per-item "Keep on this device only", download policy), remove accounts from client, `lectern-node` headless peer | desktop ↔ Android on the same Wi-Fi, then on different networks via relay; manual checklist |
| 4 | Contacts, send-a-book, shared shelves | 3 identities: share, accept, revoke |

Phase 3 ships as separate PRs into `p2p`:
- **3a (done, #36):** Devices and What-syncs settings, pairing by QR or code, per-peer
  path badge (LAN / direct / relayed), and per-item "Keep on this device only" and
  "Remove download". Gate: `scripts/e2e/devices-ui.mjs` (real UI, fake core) plus the
  Rust multi-node tests.
- **3b:** pairing on phones.
  - **Code pairing** (`lectern/pair-code/1`, `src-tauri/src/p2p/code_pair.rs`). The host
    opens "Pair a device", which adds `lectern-pair:<name>` to its mDNS record. The joiner
    opens "Join a device", sees it under Nearby, and picks it. The host commits to a
    random nonce, the joiner sends its own, and the host reveals. Both screens then show
    `sha256(host id, joiner id, nonces) mod 10⁶`. Each user taps "Codes match", and only
    when both have does either side add the other as a peer. A device in the middle would
    show different codes; it can't steer them to match because the host committed first
    (one guess in a million). Closing the dialog, "Doesn't match" on either side, or two
    minutes without an answer cancels it.
  - **QR scanning** on Android/iOS (`tauri-plugin-barcode-scanner`) fills in the key.
  - **Android Keystore:** the device key is sealed with a non-exportable AES-GCM key
    (`KeystorePlugin.kt`) and the database keeps only ciphertext. A value that can
    never open here (key gone after "clear data" or a restore onto another phone) counts
    as missing, which means a new identity. Any other Keystore error stops P2P from
    starting instead of replacing the identity.
  - **Android multicast lock** while in the foreground, so mDNS works on phones.
  - **iOS:** usage strings and the Bonjour service in `Info.ios.plist`. Nearby also needs
    Apple's multicast entitlement (see docs/ios.md). Untested, since there's no Mac here.
  - Gate: `mdns_code_pairing_*` multi-node tests, the UI e2e for both roles, and the
    Android APK on an emulator (Keystore round trip, same identity after a restart).
- **3c: cut to the scope above.** The node is LAN only: relays off, no n0 address
  lookup, mDNS always on while it runs, and the Internet/LAN settings are gone. The
  auto-sync loop, the 3 s on-change debounce, the 5-minute timer and the sync on
  foreground/startup are gone too. A round runs only from **Sync now**, once right after
  pairing, and on the other device when it's poked: after its pull, the device that
  synced pokes its peer, which pulls back once without poking again. One tap therefore
  updates both. Book files come along with a sync, and the download policy now defaults
  to *auto* on phones too, so the book is on the second device afterwards. The per-peer
  path badge and the `relay_` tests and CI step are removed. Gate:
  `lan_book_and_progress_arrive_when_the_user_syncs_and_not_before` (import, read, pair,
  read more, nothing moves, one Sync moves both ways, no bounce) plus the UI e2e.
- **3d: remove accounts from the client.** `auth.rs`, the server half of `sync.rs` (push,
  pull, blob upload/download), the deep-link plugin, the Sync server and Signed-in devices
  settings, and the server fallback when opening a book are all gone. `sync.rs` keeps only
  record encoding and LWW apply, which P2P is built on. On first launch, `forget_account`
  deletes the old sign-in token from the OS store and the account keys from `meta`, once.
  The joiner now fetches book files right after pairing (in the background), so the books
  are really on the new device without a second tap. Checked end to end against the
  Android app in an emulator, paired with a desktop-side peer
  (`p2p::tests::manual_peer`): pair → book, progress and file arrive; read further on the
  phone → Sync now → the desk has the new position. Real-device checklist:
  `docs/p2p-device-checklist.md` (phone camera, real Wi-Fi/mDNS, restarts).
- ~~`lectern-node`~~ and ~~phase 4~~ dropped (2026-11-15).

Server crate deletion is its own PR after phase 3 (`crates/server`, `deploy/`, the
hosted-pages and passkey e2e, and the server CI jobs). The client no longer depends on it.

**Branching (decided 2026-11-13):** `main` stays untouched until every phase is done.
Each phase (and its CI work) is a PR into the long-lived **`p2p`** integration branch, cut
from `main`. Stacked PRs are fine within a phase. When all phases are finished, one PR
merges `p2p` into `main`; merge `main` into `p2p` along the way to keep that final diff small.

## 5. Guardrails (phase 0 detail)
- **Lefthook** (root `devDependency`, so `pnpm install` installs the hooks):
  - `pre-commit` (parallel, staged files only where possible): `cargo fmt --check`,
    `cargo clippy --workspace --all-targets -D warnings` (when `*.rs` is staged),
    `svelte-check` (when `apps/client/**/*.{svelte,ts}` is staged).
  - `post-commit`: runs `mise run test` **in the background**, logs to
    `.git/lectern-test.log`, and sends a `notify-send` on failure. It never blocks the commit.
  - `pre-push`: full `mise run test` + p2p e2e (blocking).
- **GitHub Actions**: not wired up yet (no deploy infra). Each pipeline becomes a task
  on the GitHub Projects board: Rust lint/test, frontend check, p2p two-node e2e, Android
  build, iOS build (macOS runner), release signing. Needs `gh auth refresh -s project`.

## Decisions (2026-11-10)
1. **Transport: iroh.** No Bluetooth.
2. **Server stays** on `main` until P2P reaches parity, then it's removed in its own PR.
3. **Both LAN and public relays.** Two independent settings, both on by default:
   - *Local network*: discover and connect to peers on the same network, no internet needed.
   - *Internet*: **Public relays** (n0) / **Custom relay URL** / **Off**.
   Turning Internet off gives LAN-only mode. Each paired device shows which path it's on
   (`LAN`, `direct`, `relayed`) so the user can tell.
