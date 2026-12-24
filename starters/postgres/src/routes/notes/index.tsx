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
    <main id="main-content" class="dots-main" tabindex="-1">
      <div class="dots-intro">
        <div>
          <nav class="dots-crumb" aria-label="Breadcrumb"><a href="/" tre:nav>Workspace</a><span aria-hidden="true">/</span><span aria-current="page">Notebook</span></nav>
          <h1>Tre Dots</h1>
          <p>A place for ideas worth keeping.</p>
        </div>
        <div class="dots-grove" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
      </div>
      <div class="dots-grid">
        <section class="dots-panel dots-notebook" aria-labelledby="notebook-title">
          <header class="dots-panel-head"><h2 id="notebook-title">Notebook</h2><span>{props.notes.length} recent</span></header>
          {props.notes.length === 0 && <p class="dots-empty">Your notebook is empty. Save a note to get started.</p>}
          <ul class="dots-list">
            {props.notes.map((note) => (
              <li key={note.id}>
                <a href={`/notes/${note.id}`} tre:nav>
                  <span class="dots-node" aria-hidden="true"></span>
                  <span class="dots-note-title">{note.title}</span>
                  <span class="dots-note-id" aria-hidden="true">#{note.id}</span>
                  <span class="dots-note-arrow" aria-hidden="true">→</span>
                </a>
              </li>
            ))}
          </ul>
        </section>
        <section class="dots-panel dots-compose" aria-labelledby="new-note-title">
          <div class="dots-compose-icon" aria-hidden="true">+</div>
          <h2 id="new-note-title">New note</h2>
          <form method="post" tre:enhance>
            <label for="note-title">Title</label>
            <input id="note-title" name="title" required maxlength="80" placeholder="What’s on your mind?" />
            {props.error && <p class="dots-error" role="alert">{props.error}</p>}
            <button class="dots-button" type="submit">Save note <span aria-hidden="true">→</span></button>
          </form>
        </section>
      </div>
    </main>
  );
}
