INSERT INTO tre_region_carts (id, revision, total_cents, lines)
VALUES ($1, 1000000, 2150, '{
    "1": {"name":"Product 1","price":1050,"quantity":1,"revision":1000000},
    "2": {"name":"Product 2","price":1100,"quantity":1,"revision":1000000}
}'::jsonb)
