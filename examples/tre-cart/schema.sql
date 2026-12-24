BEGIN;

CREATE TABLE IF NOT EXISTS tre_region_carts (
    id bigint PRIMARY KEY,
    revision bigint NOT NULL CHECK (revision >= 0),
    total_cents bigint NOT NULL CHECK (total_cents >= 0),
    lines jsonb NOT NULL CHECK (jsonb_typeof(lines) = 'object')
);

INSERT INTO tre_region_carts (id, revision, total_cents, lines)
SELECT cart, 1000000, seed.total_cents, seed.lines
FROM generate_series(1, 30) AS cart
CROSS JOIN (
    SELECT sum(1000 + item * 50) AS total_cents,
           jsonb_object_agg(item::text, jsonb_build_object(
               'name', 'Product ' || item, 'price', 1000 + item * 50,
               'quantity', 1, 'revision', 1000000
           )) AS lines
    FROM generate_series(1, 12) AS item
) AS seed
ON CONFLICT (id) DO NOTHING;

COMMIT;
