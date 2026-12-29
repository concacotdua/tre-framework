import { LiveRegion } from "@tre/live";
import { Button, Card, DataTable, Field, Form } from "@tre/ui";
import { defineParams, int, oneOf, string } from "@tre/params";

const projectParams = defineParams({
  q: string("", { maxLength: 80 }),
  status: oneOf(["all", "active", "paused", "archived"], "all"),
  sort: oneOf(["newest", "name"], "newest"),
  page: int(1, { min: 1, max: 500 }),
});

type DashboardRow =
  | { item_group: 0; id: string; label: string; status: string; region: string }
  | { item_group: 1; id: string; label: string; status: null; region: null };

export async function get(ctx: any) {
  const params = projectParams.parse(ctx.searchParams);
  const like = `%${params.q}%`;
  const offset = (params.page - 1) * 20;
  // Both lists use one database round trip and share a PostgreSQL snapshot.
  const rows: DashboardRow[] = await ctx.pg.query(
    `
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
`,
    [params.q, like, params.status, params.sort, offset],
  );
  return {
    params,
    projects: rows.filter(row => row.item_group === 0),
    activity: rows.filter(row => row.item_group === 1),
    hidden: projectParams.hiddenFields(params, ["q", "page"]),
    nextHref: projectParams.href("/", params, { page: params.page + 1 }),
  };
}

export async function post(ctx: any) {
  const form = ctx.form.all();
  const name = (form.name ?? "").trim();
  const region = (form.region ?? "sgp1").trim() || "sgp1";
  if (!name || name.length > 80) {
    return { status: 422, errors: { name: "Enter a project name (1–80 chars)." } };
  }
  await ctx.pg.execute(
    `WITH created AS (
       INSERT INTO saas_projects (name, region) VALUES ($1, $2) RETURNING name
     ), logged AS (
       INSERT INTO saas_activity (summary) SELECT 'Created project ' || name FROM created
     )
     SELECT pg_notify('tre_saas_live', 'saas:activity')`,
    [name, region],
  );
  return ctx.redirect("/");
}

export default function SaasDashboard(props: any) {
  return (
    <div class="saas-grid">
      <section class="saas-primary">
        <div class="saas-page-head">
          <h1>Projects</h1>
          <form method="get" action="/" class="saas-search">
            {props.hidden.map((h: any) => (
              <input key={h.name + h.value} type="hidden" name={h.name} value={h.value} />
            ))}
            <input
              class="tre-ui-control"
              type="search"
              name="q"
              value={props.params.q}
              placeholder="Filter projects..."
              tre:debounce="250"
            />
            <button type="submit" class="tre-ui-button" data-variant="outline">Filter</button>
          </form>
        </div>

        <DataTable caption="Workspace Projects">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Status</th>
              <th scope="col">Region</th>
            </tr>
          </thead>
          <tbody>
            {props.projects.map((p: any) => (
              <tr key={p.id}>
                <td><strong>{p.label}</strong></td>
                <td><span class="saas-pill">{p.status}</span></td>
                <td><code>{p.region}</code></td>
              </tr>
            ))}
          </tbody>
        </DataTable>

        <div class="saas-pager">
          <span>Page {props.params.page}</span>
          <a href={props.nextHref}>Next page →</a>
        </div>
      </section>

      <aside class="saas-rail">
        <Card title="New project">
          <Form>
            <Field name="name" label="Project name" required maxLength={80} />
            <Field name="region" label="Region" placeholder="sgp1" />
            <Button>Create project</Button>
          </Form>
        </Card>

        <Card title="Live activity">
          <LiveRegion id="activity-feed" topic="saas:activity" fallbackRefresh={30}>
            <ul class="saas-feed">
              {props.activity.map((item: any) => (
                <li key={item.id}>{item.label}</li>
              ))}
            </ul>
          </LiveRegion>
        </Card>
      </aside>
    </div>
  );
}
