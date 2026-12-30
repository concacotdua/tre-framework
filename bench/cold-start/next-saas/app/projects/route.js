import { db } from "../db";
export async function POST(request) {
  const form = await request.formData();
  const name = String(form.get("name") ?? "").trim();
  const region = String(form.get("region") ?? "").trim() || "sgp1";
  if (!name || name.length > 80) {
    return new Response("Enter a project name (1–80 chars).", { status: 422 });
  }
  await db().query(
    `WITH created AS (INSERT INTO saas_projects (name, region) VALUES ($1, $2) RETURNING name),
       logged AS (INSERT INTO saas_activity (summary) SELECT 'Created project ' || name FROM created)
     SELECT pg_notify('tre_saas_live', 'saas:activity')`, [name, region]);
  return new Response(null, { status: 303, headers: { location: "/" } });
}
