INSERT INTO saas_projects (name, status, region)
SELECT 'bench-app-' || lpad(i::text, 4, '0'),
       (ARRAY['active', 'paused', 'archived'])[1 + i % 3],
       (ARRAY['sgp1', 'fra1', 'iad1'])[1 + i % 3]
FROM generate_series(1, 240) AS series(i)
ORDER BY i;

INSERT INTO saas_activity (summary)
SELECT 'Benchmark activity ' || i FROM generate_series(1, 16) AS series(i)
ORDER BY i;
