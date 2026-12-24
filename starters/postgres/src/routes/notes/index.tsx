import type { NotesContext } from "../../context.ts";
import { Button, Card, DataTable, Field, Input, Navigation, SmartForm, Textarea } from "@tre/ui/ui.view.tsx";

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
    error: "", draftTitle: "", draftBody: "", titleInvalid: "false", bodyInvalid: "false",
  };
}

export async function post(ctx: NotesContext) {
  const fields = ctx.form.all();
  const draftTitle = fields.title ?? "";
  const draftBody = fields.body ?? "";
  const title = draftTitle.trim();
  const body = draftBody.trim();
  const titleInvalid = !title || title.length > 80;
  const bodyInvalid = body.length > 240;
  if (titleInvalid || bodyInvalid) {
    return {
      status: 422, draftTitle, draftBody,
      error: titleInvalid ? "Enter a title with 1–80 characters." : "Keep the note body to 240 characters.",
      titleInvalid: titleInvalid ? "true" : "false",
      bodyInvalid: bodyInvalid ? "true" : "false",
    };
  }
  await ctx.pg.execute("INSERT INTO notes (title, body) VALUES ($1, $2)", [title, body]);
  return ctx.redirect("/notes");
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
      <div class="dots-grid">
        <div class="dots-compose">
          <Card labelledBy="new-note-title">
            <div class="dots-compose-icon" aria-hidden="true">+</div>
            <h2 id="new-note-title">New note</h2>
            <SmartForm action="/notes" labelledBy="new-note-title">
              <Field id="note-title" label="Title">
                <Input id="note-title" name="title" required={true} maxLength={80}
                  placeholder="What’s on your mind?" value={props.draftTitle} invalid={props.titleInvalid}
                  describedBy={props.error ? "note-error" : undefined} />
              </Field>
              <Field id="note-body" label="Note (optional)">
                <Textarea id="note-body" name="body" rows={3} maxLength={240}
                  placeholder="Add a little context" value={props.draftBody} invalid={props.bodyInvalid}
                  describedBy={props.error ? "note-error" : undefined} />
              </Field>
              {props.error && <p class="tre-ui-field-error" id="note-error" role="alert">{props.error}</p>}
              <Button type="submit">Save note <span aria-hidden="true">→</span></Button>
            </SmartForm>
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
