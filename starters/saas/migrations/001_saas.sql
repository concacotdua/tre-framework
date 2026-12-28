CREATE TABLE IF NOT EXISTS saas_projects (
  id BIGSERIAL PRIMARY KEY,
  name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'archived')),
  region TEXT NOT NULL DEFAULT 'sgp1',
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS saas_activity (
  id BIGSERIAL PRIMARY KEY,
  summary TEXT NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO saas_projects (name, status, region)
SELECT 'giong-edge-gateway', 'active', 'sgp1'
WHERE NOT EXISTS (SELECT 1 FROM saas_projects);

INSERT INTO saas_activity (summary)
SELECT 'Workspace initialized on Tre SaaS'
WHERE NOT EXISTS (SELECT 1 FROM saas_activity);
