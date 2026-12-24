UPDATE tre_region_carts
SET revision = revision + 1,
    total_cents = total_cents -
        (lines->$2::text->>'quantity')::bigint * (lines->$2::text->>'price')::integer,
    lines = lines - $2::text
WHERE id = $1 AND (lines->$2::text->>'revision')::bigint = $3
RETURNING id AS cart_id, revision, total_cents, lines = '{}'::jsonb AS empty
