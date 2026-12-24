CREATE DATABASE tre_bench_qwik;
CREATE DATABASE tre_verify_workers;
CREATE DATABASE tre_pilot_catalog;
CREATE ROLE tre_catalog_reader LOGIN PASSWORD 'tre-catalog-fixture';
\connect tre_pilot_catalog
ALTER DEFAULT PRIVILEGES FOR ROLE trebench GRANT SELECT ON TABLES TO tre_catalog_reader;
