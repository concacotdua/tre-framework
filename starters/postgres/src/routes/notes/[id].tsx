import type { NotesContext } from "../../context.ts";
import { Card, Navigation } from "@tre/ui/ui.view.tsx";

export async function get(ctx: NotesContext) {
  const id = Number(ctx.params.id);
  if (!Number.isSafeInteger(id) || id <= 0) return { id: "", title: "Note not found", body: "" };
  const note = await ctx.pg.queryOne<{ id: number; title: string; body: string }>(
    "SELECT id, title, body FROM notes WHERE id = $1",
    [id],
  );
  return note ? { id: String(note.id), title: note.title, body: note.body } : { id: "", title: "Note not found", body: "" };
}

export default function Note(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main id="main-content" class="dots-main dots-detail" tabindex="-1">
      <div class="dots-crumb"><Navigation label="Breadcrumb"><a href="/notes" tre:nav>Notebook</a><span aria-hidden="true">/</span><span aria-current="page">{props.id ? `Note #${props.id}` : "Note"}</span></Navigation></div>
      <Card labelledBy="note-detail-title">
        <span class="dots-node" aria-hidden="true"></span>
        <h1 id="note-detail-title">{props.title}</h1>
        {props.body && <p class="dots-note-body">{props.body}</p>}
        <a class="dots-back" href="/notes" tre:nav><span aria-hidden="true">←</span> All notes</a>
      </Card>
    </main>
  );
}
