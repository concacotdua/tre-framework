import type { CatalogContext } from "../context.ts";

type ModuleCard = { slug: string; name: string; category: string; summary: string };

export async function get(ctx: CatalogContext) {
  const search = (ctx.query.q ?? "").trim().slice(0, 64);
  const modules = await ctx.pg.query<ModuleCard>(
    `SELECT slug, name, category, summary FROM giong_catalog_modules
     WHERE strpos(lower(slug || ' ' || name || ' ' || category || ' ' || summary), lower($1::text)) > 0
     ORDER BY position LIMIT 48`,
    [search],
  );
  return { search, modules, emptyMessage: modules.length ? "" : "No modules match your search." };
}

export default function Catalog(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main id="main-content" class="content">
      <section class="intro">
        <h1>Build on Gióng</h1>
        <p>Find the Rust modules for your HTTP, storage and runtime stack.</p>
        <a class="primary" href="/modules/giong-web">Start with Gióng Web</a>
      </section>
      <section aria-labelledby="module-heading">
        <h2 id="module-heading">Explore modules</h2>
        <form action="/" method="get" role="search" class="search">
          <label for="module-search">Search modules</label>
          <div><input id="module-search" name="q" type="search" maxlength="64" value={props.search} /><button type="submit">Search</button></div>
        </form>
        {props.emptyMessage && <p role="status">{props.emptyMessage} <a href="/">Clear search</a></p>}
        <ul class="modules">
          {props.modules.map((entry) => (
            <li key={entry.slug} class="card">
              <p class="category">{entry.category}</p>
              <h3><a href={`/modules/${entry.slug}`}>{entry.name}</a></h3>
              <p>{entry.summary}</p>
            </li>
          ))}
        </ul>
      </section>
    </main>
  );
}
