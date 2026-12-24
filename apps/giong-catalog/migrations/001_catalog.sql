BEGIN;

CREATE TABLE IF NOT EXISTS giong_catalog_modules (
    slug text PRIMARY KEY CHECK (slug ~ '^[a-z][a-z0-9-]+$'),
    name text NOT NULL,
    category text NOT NULL,
    summary text NOT NULL,
    best_for text NOT NULL,
    operating_note text NOT NULL,
    docs_url text NOT NULL CHECK (docs_url LIKE 'https://github.com/giong-run/Giong/%'),
    position smallint NOT NULL UNIQUE
);

INSERT INTO giong_catalog_modules
    (slug, name, category, summary, best_for, operating_note, docs_url, position)
VALUES
    ('giong-web', 'Gióng Web', 'HTTP', 'Routing, middleware and JSON responses on top of Gióng HTTP.',
     'Web applications and APIs that need request IDs, timeouts or compression.',
     'Set request deadlines and body limits at the HTTP boundary. Include origin and proxy settings in rollout tests.',
     'https://github.com/giong-run/Giong/tree/main/giong-web', 1),
    ('giong-http', 'Gióng HTTP', 'HTTP', 'HTTP/1.1 and HTTP/2 primitives for native services and streamed bodies.',
     'Services that need direct control over HTTP streams or request processing.',
     'Test large responses and slow clients with the same proxy and TLS settings used in deployment.',
     'https://github.com/giong-run/Giong/tree/main/giong-http', 2),
    ('giong-postgres', 'Gióng PostgreSQL', 'Storage', 'An asynchronous PostgreSQL client and per-worker connection pool.',
     'Relational data with transactions, parameterized SQL and explicit query budgets.',
     'Size the connection budget across replicas and workers. Check the outcome of a timed-out write before retrying it.',
     'https://github.com/giong-run/Giong/tree/main/giong-postgres', 3),
    ('giong-redis', 'Gióng Redis', 'Storage', 'Redis client, connection pool and Pub/Sub support for Gióng services.',
     'Caching, short-lived state and event distribution across processes.',
     'Define expiry and stale-data behavior. Give subscribers a way to recover a current snapshot after a reconnect.',
     'https://github.com/giong-run/Giong/tree/main/giong-redis', 4),
    ('giong-mysql', 'Gióng MySQL', 'Storage', 'A native client and pool for MySQL and MariaDB.',
     'Existing MySQL or MariaDB systems that need native Rust I/O.',
     'Exercise query timeouts, connection loss and retry behavior against the specific database version you deploy.',
     'https://github.com/giong-run/Giong/tree/main/giong-mysql', 5),
    ('giong-tls', 'Gióng TLS', 'Transport', 'TLS streams backed by rustls for Gióng clients and servers.',
     'Native TLS connections with certificates and protocol negotiation.',
     'Verify certificate trust and HTTP protocol negotiation at the endpoint the client reaches.',
     'https://github.com/giong-run/Giong/tree/main/giong-tls', 6),
    ('giong-mcp', 'Gióng MCP', 'Observability', 'Runtime inspection for workers, tasks, pools and profiling.',
     'Local operational diagnosis and agent-assisted inspection.',
     'Keep the inspection endpoint inside a trusted network boundary and use its configured authentication.',
     'https://github.com/giong-run/Giong/tree/main/giong-mcp', 7),
    ('giong-compat', 'Gióng Compat', 'Integration', 'Adapters for protocols that accept Tokio or futures I/O traits.',
     'Bridging protocol libraries that accept generic I/O streams.',
     'Confirm that the selected library only needs stream traits and does not require a separate runtime.',
     'https://github.com/giong-run/Giong/tree/main/giong-compat', 8)
ON CONFLICT (slug) DO NOTHING;

COMMIT;
