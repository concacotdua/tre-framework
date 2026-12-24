import type { NotesContext } from "../../context.ts";

export async function get(ctx: NotesContext) {
  const id = Number(ctx.params.id);
  if (!Number.isSafeInteger(id) || id <= 0) return { id: "", title: "Note not found" };
  const note = await ctx.pg.queryOne<{ id: number; title: string }>(
    "SELECT id, title FROM notes WHERE id = $1",
    [id],
  );
  return note ? { id: String(note.id), title: note.title } : { id: "", title: "Note not found" };
}

export default function Note(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main id="main-content" class="dots-main dots-detail" tabindex="-1">
      <nav class="dots-crumb" aria-label="Breadcrumb"><a href="/notes" tre:nav>Notebook</a><span aria-hidden="true">/</span><span aria-current="page">{props.id ? `Note #${props.id}` : "Note"}</span></nav>
      <article class="dots-panel">
        <span class="dots-node" aria-hidden="true"></span>
        <h1>{props.title}</h1>
        <a class="dots-back" href="/notes" tre:nav><span aria-hidden="true">←</span> All notes</a>
      </article>
    </main>
  );
}
