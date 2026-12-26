import { Icon } from "@tre/icons";
import type { SessionPolicy } from "@tre/auth";
import type { NotesContext } from "../../context.ts";
import { Button, Card, Field, Form, Navigation, Toast } from "@tre/ui";

export const session: SessionPolicy = "required";

export async function get(ctx: NotesContext) {
  const id = ctx.params.id;
  if (!/^[1-9][0-9]{0,18}$/.test(id) || BigInt(id) > 9223372036854775807n) {
    throw Object.assign(new Error("Note not found"), { status: 404 });
  }
  const note = await ctx.pg.queryOne<{ id: string; title: string; body: string; tags: string }>(
    "SELECT id::text, title, body, array_to_string(tags, ', ') AS tags FROM notes WHERE id = $1::bigint AND owner_id = $2::bigint",
    [id, ctx.user.id],
  );
  if (!note) throw Object.assign(new Error("Note not found"), { status: 404 });
  return note;
}

export async function post(ctx: NotesContext) {
  const id = ctx.params.id;
  if (!/^[1-9][0-9]{0,18}$/.test(id) || BigInt(id) > 9223372036854775807n) {
    throw Object.assign(new Error("Note not found"), { status: 404 });
  }
  const fields = ctx.form.all();
  if (fields.intent === "delete") {
    const count = await ctx.pg.execute(
      "DELETE FROM notes WHERE id = $1::bigint AND owner_id = $2::bigint", [id, ctx.user.id],
    );
    if (!count) throw Object.assign(new Error("Note not found"), { status: 404 });
    return ctx.flash("/notes", "Note deleted.");
  }

  if (fields.intent !== "edit") return { status: 422, error: "Choose an action." };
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

  const count = await ctx.pg.execute(
    "UPDATE notes SET title=$3, body=$4, tags=string_to_array($5, ',') WHERE id=$1::bigint AND owner_id=$2::bigint",
    [id, ctx.user.id, title, body, tags.join(",")],
  );
  if (!count) throw Object.assign(new Error("Note not found"), { status: 404 });
  return ctx.flash(`/notes/${id}`, "Note updated.");
}

export default function Note(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main id="main-content" class="dots-main dots-detail" tabindex="-1">
      <div class="dots-crumb"><Navigation label="Breadcrumb"><a href="/notes" tre:nav>Notebook</a><span aria-hidden="true">/</span><span aria-current="page">Note #{props.id}</span></Navigation></div>
      <Toast duration={8000} />
      <Card labelledBy="note-detail-title">
        <span class="dots-node" aria-hidden="true"></span>
        <h1 id="note-detail-title">{props.title}</h1>
        {props.body && <p class="dots-note-body">{props.body}</p>}
        <Form label="Edit note">
          <input type="hidden" name="intent" value="edit" />
          <Field name="title" label="Title" value={props.title} required maxLength={80} />
          <Field name="body" label="Note" value={props.body} as="textarea" rows={3} maxLength={240} />
          <Field name="tags" label="Tags" value={props.tags} maxLength={144} />
          <Button>Save changes</Button>
        </Form>
        <div class="dots-detail-actions">
          <a class="dots-back" href="/notes"><span aria-hidden="true">←</span> All notes</a>
          <Form label="Delete note">
            <input type="hidden" name="intent" value="delete" />
            <Button><Icon name="trash" size={16} /> Delete note</Button>
          </Form>
        </div>
      </Card>
    </main>
  );
}
