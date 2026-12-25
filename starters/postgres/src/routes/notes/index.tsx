import type { NotesContext } from "../../context.ts";
import { Button, Card, DataTable, Field, Form, Input, Navigation, Toast } from "@tre/ui";

export async function get(ctx: NotesContext) {
  const search = (ctx.query.q ?? "").trim().slice(0, 80);
  const oldest = ctx.query.sort === "oldest";
  const pageNumber = Number(ctx.query.page ?? 1);
  const page = Number.isSafeInteger(pageNumber) && pageNumber >= 1 && pageNumber <= 100 ? pageNumber : 1;
  const direction = oldest ? "ASC" : "DESC";
  const pageSize = 10;
  const rows = await ctx.pg.query<{ id: number; title: string }>(
    `SELECT id, title FROM notes
     WHERE strpos(lower(title), lower($1::text)) > 0 OR $1::text = ''
     ORDER BY id ${direction} LIMIT 11 OFFSET $2::bigint`,
    [search, (page - 1) * pageSize],
  );
  const query = `/notes?q=${encodeURIComponent(search)}&sort=${oldest ? "oldest" : "newest"}`;
  const previous = page > 1 ? `${query}&page=${page - 1}` : "";
  const next = rows.length > pageSize && page < 100 ? `${query}&page=${page + 1}` : "";
  return {
    notes: rows.slice(0, pageSize), search, oldest, page, previous, next,
    paginated: Boolean(previous || next),
  };
}

export async function post(ctx: NotesContext) {
  const fields = ctx.form.all();
  const title = (fields.title ?? "").trim();
  const body = (fields.body ?? "").trim();
  const titleInvalid = !title || title.length > 80;
  const bodyInvalid = body.length > 240;
  if (titleInvalid || bodyInvalid) {
    return { status: 422, errors: {
      ...(titleInvalid ? { title: "Enter a title with 1–80 characters." } : {}),
      ...(bodyInvalid ? { body: "Keep the note body to 240 characters." } : {}),
    } };
  }
  await ctx.pg.execute("INSERT INTO notes (title, body) VALUES ($1, $2)", [title, body]);
  return ctx.flash("/notes", "Note saved.");
}

export default function Notes(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main id="main-content" class="dots-main" tabindex="-1">
      <div class="dots-intro">
        <div>
          <div class="dots-crumb"><Navigation label="Breadcrumb"><a href="/" tre:nav>Workspace</a><span aria-hidden="true">/</span><span aria-current="page">Notebook</span></Navigation></div>
          <h1>Tre Dots</h1>
          <p>A place for ideas worth keeping.</p>
        </div>
        <div class="dots-grove" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
      </div>
      <Toast duration={8000} />
      <div class="dots-grid">
        <div class="dots-compose">
          <Card title="New note">
            <div class="dots-compose-icon" aria-hidden="true">+</div>
            <Form>
              <Field name="title" label="Title" required maxLength={80} placeholder="What’s on your mind?" />
              <Field name="body" label="Note (optional)" as="textarea" rows={3} maxLength={240}
                placeholder="Add a little context" />
              <Button>Save note <span aria-hidden="true">→</span></Button>
            </Form>
          </Card>
        </div>
        <div class="dots-notebook">
          <Card labelledBy="notebook-title">
            <header class="dots-panel-head"><h2 id="notebook-title">Notebook</h2><span>{props.notes.length} shown</span></header>
            <form class="dots-filter" method="get" action="/notes" aria-label="Filter notes">
              <label class="dots-visually-hidden" for="note-search">Search titles</label>
              <Input id="note-search" name="q" value={props.search} maxLength={80} placeholder="Search titles" />
              <label class="dots-visually-hidden" for="note-sort">Sort notes</label>
              <select class="tre-ui-control" id="note-sort" name="sort">
                <option value="newest">Newest first</option>
                <option value="oldest" selected={props.oldest ? true : undefined}>Oldest first</option>
              </select>
              <Button type="submit">Apply</Button>
            </form>
            {props.notes.length === 0 && <p class="dots-empty">No notes found.</p>}
            <DataTable caption="Notes">
              <thead><tr><th scope="col">Title</th><th scope="col">Note ID</th></tr></thead>
              <tbody>
                {props.notes.map((note) => (
                  <tr key={note.id}>
                    <td><a href={`/notes/${note.id}`} tre:nav><span class="dots-node" aria-hidden="true"></span><span class="dots-note-title">{note.title}</span><span class="dots-note-arrow" aria-hidden="true">→</span></a></td>
                    <td class="dots-note-id">#{note.id}</td>
                  </tr>
                ))}
              </tbody>
            </DataTable>
            {props.paginated && <div class="dots-pagination">
              <Navigation label="Notebook pages">
                {props.previous && <a href={props.previous} rel="prev" tre:nav>Previous</a>}
                <span aria-current="page">Page {props.page}</span>
                {props.next && <a href={props.next} rel="next" tre:nav>Next</a>}
              </Navigation>
            </div>}
          </Card>
        </div>
      </div>
    </main>
  );
}
