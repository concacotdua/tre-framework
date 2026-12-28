import { SQL } from "bun";

// Keep the SQL identical to the Tre SaaS loader for framework comparisons.
const dashboardQuery = `
WITH projects AS (
  SELECT id, name, status, region
  FROM saas_projects
  WHERE ($1 = '' OR name ILIKE $2)
    AND ($3 = 'all' OR status = $3)
  ORDER BY CASE WHEN $4 = 'name' THEN name END, id DESC
  LIMIT 20 OFFSET $5
), activity AS (
  SELECT id, summary
  FROM saas_activity
  ORDER BY id DESC
  LIMIT 8
)
SELECT item_group, items.id::text AS id, label, status, region
FROM (
  SELECT 0 AS item_group, id, name AS label, status, region,
         CASE WHEN $4 = 'name' THEN name END AS sort_name
  FROM projects
  UNION ALL
  SELECT 1, id, summary, NULL, NULL, NULL
  FROM activity
) AS items
ORDER BY item_group, sort_name, items.id DESC
`;

type DashboardRow =
  | { item_group: 0; id: string; label: string; status: string; region: string }
  | { item_group: 1; id: string; label: string; status: null; region: null };

let pool: SQL | undefined;

function database() {
  if (pool) return pool;
  const url = process.env.TRE_QWIK_DATABASE_URL;
  const max = Number(process.env.TRE_DB_POOL_PER_WORKER ?? "2");
  if (!url || !Number.isInteger(max) || max < 1) {
    throw new Error("Configure the benchmark PostgreSQL URL and pool limit");
  }
  return pool = new SQL(url, { max });
}

export async function loadProjects(url: URL) {
  const q = (url.searchParams.get("q") ?? "").trim().slice(0, 80);
  const requestedStatus = url.searchParams.get("status") ?? "";
  const status = ["active", "paused", "archived"].includes(requestedStatus) ? requestedStatus : "all";
  const sort = url.searchParams.get("sort") === "name" ? "name" : "newest";
  const number = Number(url.searchParams.get("page") || "1");
  const page = Number.isInteger(number) ? Math.max(1, Math.min(500, number)) : 1;
  const offset = (page - 1) * 20;
  const rows = await database().unsafe(dashboardQuery, [q, `%${q}%`, status, sort, offset]) as DashboardRow[];

  const route = new URLSearchParams();
  if (q) route.set("q", q);
  if (status !== "all") route.set("status", status);
  if (sort !== "newest") route.set("sort", sort);
  route.set("page", String(Math.min(500, page + 1)));
  return {
    q, status, sort, page, nextHref: `/?${route}`,
    projects: rows.filter(row => row.item_group === 0),
    activity: rows.filter(row => row.item_group === 1),
  };
}

export async function createProject(name: string, region: string) {
  await database().unsafe(
    `WITH created AS (
       INSERT INTO saas_projects (name, region) VALUES ($1, $2) RETURNING name
     ), logged AS (
       INSERT INTO saas_activity (summary) SELECT 'Created project ' || name FROM created
     )
     SELECT pg_notify('tre_saas_live', 'saas:activity')`,
    [name, region],
  );
}
