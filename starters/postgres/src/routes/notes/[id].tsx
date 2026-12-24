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
  return <main><h1>{props.title}</h1><p>Note #{props.id}</p></main>;
}
