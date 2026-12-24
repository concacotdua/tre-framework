BEGIN;

CREATE TABLE IF NOT EXISTS notes (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80)
);

ALTER TABLE notes ADD COLUMN IF NOT EXISTS body text NOT NULL DEFAULT ''
    CHECK (char_length(body) <= 240);

COMMIT;
