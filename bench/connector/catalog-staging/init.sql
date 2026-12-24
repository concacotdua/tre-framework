CREATE ROLE catalog_reader LOGIN PASSWORD 'local-reader';
ALTER DEFAULT PRIVILEGES FOR ROLE catalog_owner GRANT SELECT ON TABLES TO catalog_reader;
