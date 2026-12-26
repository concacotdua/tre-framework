BEGIN;

INSERT INTO notes (title, body, tags, owner_id)
SELECT 'QA shared ' || n, 'pagination fixture', '{ideas,work}'::text[], id
FROM tre_auth_users CROSS JOIN generate_series(1, 12) n WHERE email = :'first_email';

INSERT INTO notes (title, body, tags, owner_id)
SELECT 'QA ideas only', '', '{ideas}'::text[], id FROM tre_auth_users WHERE email = :'first_email'
UNION ALL
SELECT 'QA work only', '', '{work}'::text[], id FROM tre_auth_users WHERE email = :'first_email'
UNION ALL
SELECT 'QA other account', '', '{ideas,work}'::text[], id FROM tre_auth_users WHERE email = :'second_email';

COMMIT;
