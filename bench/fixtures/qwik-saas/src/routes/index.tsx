import { component$ } from "@builder.io/qwik";
import { Form, routeAction$, routeLoader$ } from "@builder.io/qwik-city";
import { createProject, loadProjects } from "../projects.server";

export const useProjects = routeLoader$(({ url }) => loadProjects(url));
export const useCreateProject = routeAction$(async (fields, event) => {
  const name = typeof fields.name === "string" ? fields.name : "";
  const region = typeof fields.region === "string" ? fields.region : "";
  if (!name.trim() || name.trim().length > 80) {
    return event.fail(422, { name, region, error: "Enter a project name (1–80 chars)." });
  }
  await createProject(name.trim(), region.trim() || "sgp1");
  throw event.redirect(303, "/");
});

export default component$(() => {
  const { q, status, sort, page, nextHref, projects, activity } = useProjects().value;
  const action = useCreateProject();
  return (
    <div class="saas-grid">
      <section class="saas-primary">
        <div class="saas-page-head">
          <h1>Projects</h1>
          <form method="get" action="/" class="saas-search">
            {status !== "all" && <input type="hidden" name="status" value={status} />}
            {sort !== "newest" && <input type="hidden" name="sort" value={sort} />}
            <input class="tre-ui-control" type="search" name="q" value={q} placeholder="Filter projects..." />
            <button class="tre-ui-button" type="submit" data-variant="outline">Filter</button>
          </form>
        </div>
        <div class="tre-ui-table-wrap">
          <table class="tre-ui-table">
            <caption>Workspace Projects</caption>
            <thead><tr><th scope="col">Name</th><th scope="col">Status</th><th scope="col">Region</th></tr></thead>
            <tbody>{projects.map(project => (
              <tr key={project.id}>
                <td><strong>{project.name}</strong></td>
                <td><span class="saas-pill">{project.status}</span></td>
                <td><code>{project.region}</code></td>
              </tr>
            ))}</tbody>
          </table>
        </div>
        <div class="saas-pager"><span>Page {page}</span><a href={nextHref}>Next page →</a></div>
      </section>
      <aside class="saas-rail">
        <section class="tre-ui-card" aria-labelledby="new-project">
          <h2 id="new-project">New project</h2>
          <Form action={action} class="tre-ui-form" aria-labelledby="new-project">
            <div class="tre-ui-field">
              <label for="project-name">Project name</label>
              <input id="project-name" class="tre-ui-control" name="name" required maxLength={80}
                value={action.value?.name} aria-invalid={action.value?.error ? "true" : undefined} />
              {action.value?.error && <p role="alert" class="tre-ui-field-error">{action.value.error}</p>}
            </div>
            <div class="tre-ui-field">
              <label for="project-region">Region</label>
              <input id="project-region" class="tre-ui-control" name="region" placeholder="sgp1" value={action.value?.region} />
            </div>
            <button class="tre-ui-button" type="submit">Create project</button>
          </Form>
        </section>
        <section class="tre-ui-card" aria-labelledby="live-activity">
          <h2 id="live-activity">Live activity</h2>
          <ul class="saas-feed">{activity.map(item => <li key={item.id}>{item.summary}</li>)}</ul>
        </section>
      </aside>
    </div>
  );
});
