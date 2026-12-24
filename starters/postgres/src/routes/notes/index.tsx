import type { NotesContext } from "../../context.ts";

export async function get(ctx: NotesContext) {
  const notes = await ctx.pg.query<{ id: number; title: string }>(
    "SELECT id, title FROM notes ORDER BY id DESC LIMIT 30",
  );
  return { notes, error: "" };
}

export async function post(ctx: NotesContext) {
  const title = ctx.form.text("title", { min: 1, max: 80 });
  await ctx.pg.execute("INSERT INTO notes (title) VALUES ($1)", [title]);
  return ctx.redirect("/notes");
}

export default function Notes(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main>
      <h1>Notes</h1>
      <form method="post" tre:enhance>
        <label for="note-title">Title</label>
        <input id="note-title" name="title" required maxlength="80" />
        <button type="submit">Save note</button>
      </form>
      {props.error && <p role="alert">{props.error}</p>}
      <ul>
        {props.notes.map((note) => (
          <li key={note.id}><a href={`/notes/${note.id}`} tre:nav>{note.title}</a></li>
        ))}
      </ul>
    </main>
  );
}
