BEGIN;

CREATE TABLE IF NOT EXISTS tre_region_bench_notes (
    id bigint PRIMARY KEY,
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80),
    revision bigint NOT NULL CHECK (revision >= 0)
);

INSERT INTO tre_region_bench_notes (id, title, revision)
SELECT id, 'Benchmark note 0000000', 1000000 FROM generate_series(1, 30) AS id
ON CONFLICT (id) DO NOTHING;

COMMIT;
