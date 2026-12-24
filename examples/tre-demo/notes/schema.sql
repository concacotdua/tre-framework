BEGIN;

CREATE TABLE IF NOT EXISTS tre_region_notes (
    id bigint GENERATED ALWAYS AS IDENTITY (START WITH 3) PRIMARY KEY,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80),
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0)
);

INSERT INTO tre_region_notes (id, title) OVERRIDING SYSTEM VALUE
VALUES (1, 'First note'), (2, 'Second note')
ON CONFLICT (id) DO NOTHING;

COMMIT;
