import { type GiongCtx, type PropsOf } from "../../../../../packages/city/src/index.ts";

export async function get(ctx: GiongCtx) {
  const id = Number(ctx.params.id);
  if (!Number.isInteger(id) || id <= 0) {
    return { id: ctx.params.id, title: "Task not found" };
  }
  const row = await ctx.pg.queryOne<{ id: number; title: string }>(
    "SELECT id, title FROM tre_tasks WHERE id = $1",
    [id],
  );
  return row ? { id: String(row.id), title: row.title } : { id: ctx.params.id, title: "Task not found" };
}

export default function TaskDetail(props: PropsOf<typeof get>) {
  return (
    <main>
      <h1>{props.title}</h1>
      <p>Task #{props.id}</p>
      <a href="/" tre:nav>Back to tasks</a>
    </main>
  );
}
