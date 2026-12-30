import { db } from "./db";
export const dynamic = "force-dynamic";
export default async function Page({ searchParams }) {
  const query = await searchParams;
  const q = typeof query.q === "string" ? query.q.slice(0, 80) : "";
  const status = ["active", "paused", "archived"].includes(query.status) ? query.status : "all";
  const sort = query.sort === "name" ? "name" : "newest";
  const page = Math.max(1, Math.min(500, Number.parseInt(query.page, 10) || 1));
  const { rows } = await db().query(
    `SELECT id, name, status, region FROM saas_projects
     WHERE ($1 = '' OR name ILIKE $2) AND ($3 = 'all' OR status = $3)
     ORDER BY CASE WHEN $4 = 'name' THEN name END ASC, id DESC LIMIT 20 OFFSET $5`,
    [q, `%${q}%`, status, sort, (page - 1) * 20]
  );
  const activity = await db().query("SELECT id, summary FROM saas_activity ORDER BY id DESC LIMIT 8");
  return <main><h1>Projects</h1>
    <form method="get" action="/"><input type="search" name="q" defaultValue={q} aria-label="Search projects" />
      <input type="hidden" name="status" value={status} /><input type="hidden" name="sort" value={sort} />
      <button>Filter</button>
    </form>
    <table><caption>Workspace Projects</caption><thead><tr><th>Name</th><th>Status</th><th>Region</th></tr></thead>
      <tbody>{rows.map(project => <tr key={project.id}><td>{project.name}</td><td>{project.status}</td><td>{project.region}</td></tr>)}</tbody>
    </table>
    <a href={`/?${new URLSearchParams({q,status,sort,page:String(page+1)})}`}>Next page</a>
    <h2>New project</h2><form action="/projects" method="post">
      <label>Project name <input name="name" required maxLength={80}/></label><label>Region <input name="region" /></label>
      <button>Create project</button></form>
    <h2>Live activity</h2><ul>{activity.rows.map(row => <li key={row.id}>{row.summary}</li>)}</ul>
  </main>;
}
