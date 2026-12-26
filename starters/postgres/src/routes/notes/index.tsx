import { Icon } from "@tre/icons";
import type { SessionPolicy } from "@tre/auth";
import { defineParams, int, list, oneOf, string } from "@tre/params";
import type { NotesContext } from "../../context.ts";
import { Button, Card, DataTable, Field, Form, Input, Navigation, Toast } from "@tre/ui";

export const session: SessionPolicy = "required";

const params = defineParams({
  q: string("", { maxLength: 80 }),
  sort: oneOf(["newest", "oldest"]),
  tag: list({ maxItems: 6 }),
  page: int(1, { min: 1, max: 100 }),
});

export async function get(ctx: NotesContext) {
  const filters = params.parse(ctx.searchParams);
  filters.tag = filters.tag.filter((tag) => /^[a-z0-9-]{1,20}$/.test(tag));
  const oldest = filters.sort === "oldest";
  const direction = oldest ? "ASC" : "DESC";
  const pageSize = 10;
  const rows = await ctx.pg.query<{ id: string; title: string; tags: string }>(
    `SELECT id::text, title, array_to_string(tags, ', ') AS tags FROM notes
     WHERE owner_id = $1::bigint
       AND (strpos(lower(title), lower($2::text)) > 0 OR $2::text = '')
       AND tags @> string_to_array($3::text, ',')
     ORDER BY notes.id ${direction} LIMIT 11 OFFSET $4::bigint`,
    [ctx.user.id, filters.q, filters.tag.join(","), (filters.page - 1) * pageSize],
  );
  const available = await ctx.pg.query<{ name: string }>(
    "SELECT DISTINCT unnest(tags) AS name FROM notes WHERE owner_id = $1::bigint ORDER BY name LIMIT 24",
    [ctx.user.id],
  );
  const tags = [...new Set([...filters.tag, ...available.map(({ name }) => name)])].sort()
    .map((name) => ({ name, selected: filters.tag.includes(name) }));
  const previous = filters.page > 1 ? params.href("/notes", filters, { page: filters.page - 1 }) : "";
  const next = rows.length > pageSize && filters.page < 100
    ? params.href("/notes", filters, { page: filters.page + 1 }) : "";
  return {
    notes: rows.slice(0, pageSize), tags, hasTags: tags.length > 0, search: filters.q, oldest,
    page: filters.page, previous, next, paginated: Boolean(previous || next),
  };
}

export async function post(ctx: NotesContext) {
  const fields = ctx.form.all();
  const title = (fields.title ?? "").trim();
  const body = (fields.body ?? "").trim();
  const tags = [...new Set((fields.tags ?? "").split(",").map((tag) => tag.trim().toLowerCase()).filter(Boolean))];
  const errors = {
    ...(!title || title.length > 80 ? { title: "Enter a title with 1–80 characters." } : {}),
    ...(body.length > 240 ? { body: "Keep the note body to 240 characters." } : {}),
    ...(tags.length > 6 || tags.some((tag) => !/^[a-z0-9-]{1,20}$/.test(tag))
      ? { tags: "Use up to six tags with letters a–z, digits or hyphens." } : {}),
  };
  if (Object.keys(errors).length) return { status: 422, errors };

  await ctx.pg.execute(
    "INSERT INTO notes (owner_id, title, body, tags) VALUES ($1::bigint, $2, $3, string_to_array($4, ','))",
    [ctx.user.id, title, body, tags.join(",")],
  );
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
        <div class="dots-grove" data-tre-parallax aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
      </div>
      <Toast duration={8000} />
      <div class="dots-grid">
        <div class="dots-compose">
          <Card title="New note">
            <div class="dots-compose-icon"><Icon name="plus" size={19} /></div>
            <Form>
              <Field name="title" label="Title" required maxLength={80} placeholder="What’s on your mind?" />
              <Field name="body" label="Note (optional)" as="textarea" rows={3} maxLength={240}
                placeholder="Add a little context" />
              <Field name="tags" label="Tags (optional)" maxLength={144} placeholder="work, ideas" />
              <Button>Save note <Icon name="chevron-right" size={16} /></Button>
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
              <Button type="submit"><Icon name="search" size={16} /> Apply</Button>
              {props.hasTags && <fieldset class="dots-tags">
                <legend>Filter by tags</legend>
                {props.tags.map((tag) => <label key={tag.name}>
                  <input type="checkbox" name="tag" value={tag.name} checked={tag.selected ? true : undefined} />
                  <span>{tag.name}</span>
                </label>)}
              </fieldset>}
            </form>
            {props.notes.length === 0 && <p class="dots-empty">No notes found.</p>}
            <DataTable caption="Notes">
              <thead><tr><th scope="col">Title</th><th scope="col">Tags</th><th scope="col">Note ID</th></tr></thead>
              <tbody>
                {props.notes.map((note) => (
                  <tr key={note.id}>
                    <td><a href={`/notes/${note.id}`}><span class="dots-node" aria-hidden="true"></span><span class="dots-note-title">{note.title}</span><span class="dots-note-arrow"><Icon name="chevron-right" size={16} /></span></a></td>
                    <td class="dots-note-tags">{note.tags}</td>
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
