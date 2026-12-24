WITH added AS (
    UPDATE tre_region_carts
    SET revision = revision + 1,
        total_cents = total_cents + 1000 + $2::integer * 50,
        lines = jsonb_set(lines, ARRAY[$2::integer::text], jsonb_build_object(
            'name', 'Product ' || $2::integer::text, 'price', 1000 + $2::integer * 50,
            'quantity', 1, 'revision', revision + 1
        ))
    WHERE id = $1 AND revision = $3 AND NOT (lines ? $2::integer::text)
    RETURNING id AS cart_id, revision, total_cents, lines->$2::integer::text AS item
)
SELECT cart_id, revision, total_cents, $2::integer::bigint AS item_id,
       item->>'name' AS name, (item->>'price')::integer AS price,
       (item->>'quantity')::integer AS quantity, (item->>'revision')::bigint AS item_revision
FROM added
