WITH changed AS (
    UPDATE tre_region_carts
    SET revision = revision + 1,
        total_cents = total_cents +
            ($3::integer - (lines->$2::text->>'quantity')::integer)::bigint *
            (lines->$2::text->>'price')::integer,
        lines = jsonb_set(lines, ARRAY[$2::text], (lines->$2::text) ||
            jsonb_build_object('quantity', $3::integer, 'revision', revision + 1))
    WHERE id = $1 AND (lines->$2::text->>'revision')::bigint = $4
    RETURNING id AS cart_id, revision, total_cents, lines->$2::text AS item
)
SELECT cart_id, revision, total_cents, $2::text::bigint AS item_id,
       item->>'name' AS name, (item->>'price')::integer AS price,
       (item->>'quantity')::integer AS quantity, (item->>'revision')::bigint AS item_revision
FROM changed
