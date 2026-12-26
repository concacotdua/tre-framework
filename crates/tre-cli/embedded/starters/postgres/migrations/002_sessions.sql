BEGIN;

CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TABLE IF NOT EXISTS tre_auth_users (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email text UNIQUE NOT NULL CHECK (email = lower(email)),
    password_hash text NOT NULL,
    attempts integer NOT NULL DEFAULT 0,
    attempt_window timestamptz NOT NULL DEFAULT '-infinity'
);

CREATE TABLE IF NOT EXISTS tre_auth_sessions (
    token_hash bytea PRIMARY KEY,
    csrf_token text NOT NULL,
    user_id bigint REFERENCES tre_auth_users ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);
CREATE INDEX IF NOT EXISTS tre_auth_sessions_expiry ON tre_auth_sessions (expires_at);

ALTER TABLE notes ADD COLUMN IF NOT EXISTS owner_id bigint REFERENCES tre_auth_users;
ALTER TABLE notes ADD COLUMN IF NOT EXISTS tags text[] NOT NULL DEFAULT '{}';
CREATE INDEX IF NOT EXISTS notes_owner_id ON notes (owner_id, id);

COMMIT;
