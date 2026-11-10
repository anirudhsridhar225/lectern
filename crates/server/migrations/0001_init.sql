CREATE EXTENSION IF NOT EXISTS citext;

CREATE TABLE users (
    id                uuid PRIMARY KEY,
    email             citext UNIQUE,
    email_verified_at timestamptz,
    password_hash     text,
    display_name      text NOT NULL DEFAULT '',
    -- Bumped to invalidate every browser login cookie (password reset, "sign out everywhere").
    session_epoch     integer NOT NULL DEFAULT 0,
    -- Per-user sync cursor; see sync::apply.
    sync_seq          bigint NOT NULL DEFAULT 0,
    created_at        timestamptz NOT NULL DEFAULT now()
);

-- Google / Apple sign-ins linked to a user.
CREATE TABLE identities (
    provider   text NOT NULL,
    subject    text NOT NULL,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email      text,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, subject)
);
CREATE INDEX identities_user ON identities(user_id);

CREATE TABLE passkeys (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    credential   jsonb NOT NULL,
    name         text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz
);
CREATE INDEX passkeys_user ON passkeys(user_id);

-- In-flight WebAuthn ceremonies (server-side state; the browser only holds the id).
CREATE TABLE webauthn_challenges (
    id         uuid PRIMARY KEY,
    user_id    uuid REFERENCES users(id) ON DELETE CASCADE,
    kind       text NOT NULL,
    state      jsonb NOT NULL,
    expires_at timestamptz NOT NULL
);

-- One row per signed-in app install. Refresh tokens rotate on every use.
CREATE TABLE sessions (
    id                 uuid PRIMARY KEY,
    user_id            uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_name        text NOT NULL DEFAULT '',
    refresh_hash       bytea NOT NULL UNIQUE,
    prev_refresh_hash  bytea,
    rotated_at         timestamptz NOT NULL DEFAULT now(),
    created_at         timestamptz NOT NULL DEFAULT now(),
    last_used_at       timestamptz NOT NULL DEFAULT now(),
    revoked_at         timestamptz
);
CREATE INDEX sessions_user ON sessions(user_id);
CREATE INDEX sessions_prev ON sessions(prev_refresh_hash);

-- OAuth authorization codes for the app (single use, short-lived).
CREATE TABLE auth_codes (
    code_hash      bytea PRIMARY KEY,
    user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    redirect_uri   text NOT NULL,
    code_challenge text NOT NULL,
    device_name    text NOT NULL DEFAULT '',
    expires_at     timestamptz NOT NULL
);

-- Email verification and password reset links.
CREATE TABLE email_tokens (
    token_hash bytea PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    purpose    text NOT NULL,
    expires_at timestamptz NOT NULL
);

-- Synced records (see lectern_proto::Record), last-writer-wins per (user, kind, id).
CREATE TABLE records (
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind       text NOT NULL,
    id         text NOT NULL,
    updated_at bigint NOT NULL,
    device_id  text NOT NULL,
    deleted    boolean NOT NULL,
    data       jsonb NOT NULL,
    seq        bigint NOT NULL,
    PRIMARY KEY (user_id, kind, id)
);
CREATE INDEX records_user_seq ON records(user_id, seq);

-- Book files are stored once on disk by sha256; user_blobs says who may read them.
CREATE TABLE blobs (
    sha        text PRIMARY KEY,
    size       bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE user_blobs (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sha     text NOT NULL REFERENCES blobs(sha),
    PRIMARY KEY (user_id, sha)
);
CREATE INDEX user_blobs_sha ON user_blobs(sha);
