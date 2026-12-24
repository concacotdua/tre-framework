import type { CatalogContext } from "../../context.ts";

type ModuleDetail = { name: string; category: string; summary: string; best_for: string; operating_note: string; docs_url: string };

export async function get(ctx: CatalogContext) {
  const slug = ctx.params.slug ?? "";
  if (!/^[a-z][a-z0-9-]{1,48}$/.test(slug)) {
    throw Object.assign(new Error("Module not found"), { status: 404 });
  }
  const module = await ctx.pg.queryOne<ModuleDetail>(
    `SELECT name, category, summary, best_for, operating_note, docs_url
     FROM giong_catalog_modules WHERE slug = $1`,
    [slug],
  );
  if (!module) throw Object.assign(new Error("Module not found"), { status: 404 });
  return module;
}

export default function Module(props: Awaited<ReturnType<typeof get>>) {
  const noteHidden = signal(true);
  return (
    <main id="main-content" class="content detail">
      <a class="back" href="/">All modules</a>
      <p class="category">{props.category}</p>
      <h1>{props.name}</h1>
      <p class="summary">{props.summary}</p>
      <section aria-labelledby="use-heading">
        <h2 id="use-heading">When to use it</h2>
        <p>{props.best_for}</p>
        <p><a class="primary" href={props.docs_url}>Read integration docs</a></p>
      </section>
      <details>
        <summary>Deployment notes</summary>
        <p>{props.operating_note}</p>
      </details>
      <div class="copy-helper">
        <button type="button" on:click={() => { noteHidden.value = !noteHidden.value; }}>Toggle rollout checklist</button>
        <p bind:hidden={noteHidden}>Check readiness, set resource budgets and verify rollback before rollout.</p>
      </div>
    </main>
  );
}
