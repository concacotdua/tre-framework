CREATE TABLE IF NOT EXISTS tre_catalog_products (
    id bigint PRIMARY KEY,
    title text NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0)
);

INSERT INTO tre_catalog_products (id, title, revision)
SELECT id, 'Product ' || id, 1 FROM generate_series(1, 24) AS id
ON CONFLICT (id) DO NOTHING;
