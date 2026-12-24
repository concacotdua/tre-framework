SELECT c.id AS cart_id, c.revision, c.total_cents,
       e.key::bigint AS item_id, e.item->>'name' AS name, (e.item->>'price')::integer AS price,
       (e.item->>'quantity')::integer AS quantity, (e.item->>'revision')::bigint AS item_revision
FROM tre_region_carts AS c LEFT JOIN LATERAL jsonb_each(c.lines) AS e(key, item) ON true
WHERE c.id = $1 ORDER BY e.key::bigint
