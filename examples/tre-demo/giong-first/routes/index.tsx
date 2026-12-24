import { live, signal, tool, type GiongCtx, type PropsOf } from "../../../../packages/city/src/index.ts";

export async function get(ctx: GiongCtx) {
  const tasks = await ctx.pg.query<{ id: number; title: string }>(
    "SELECT id, title FROM tre_tasks ORDER BY id DESC LIMIT 100",
  );
  return { tasks, error: "" };
}

export async function post(ctx: GiongCtx) {
  const title = ctx.form.text("title", { min: 1, max: 80 });
  await ctx.pg.execute("INSERT INTO tre_tasks (title) VALUES ($1)", [title]);
  await ctx.live.publish("board:updates", title);
  return ctx.redirect("/");
}

export const mcp = tool("create_task", {
  description: "Create a task in the Giong-First task board",
  schema: { title: "string" },
  run: async (ctx, input: { title: string }) => {
    const title = typeof input.title === "string" ? input.title.trim() : "";
    if (!title || title.length > 80) throw new Error("Enter a task title between 1 and 80 characters.");
    await ctx.pg.execute("INSERT INTO tre_tasks (title) VALUES ($1)", [title]);
    await ctx.live.publish("board:updates", title);
    return { created: title };
  },
});

export default function TaskBoard(props: PropsOf<typeof get>) {
  const clicks = signal(0);
  const latest = live("board:updates", "ready");

  return (
    <main>
      <h1>Task Board ({latest})</h1>
      <form method="post" tre:enhance>
        <label for="task-title-input">Task title</label>
        <input id="task-title-input" name="title" />
        <button type="submit">Add task</button>
      </form>
      <button type="button" on:click={() => { clicks.value++; }}>
        Local clicks: {clicks}
      </button>
      {props.error && <p role="alert">{props.error}</p>}
      <ul id="tasks">
        {props.tasks.map((task) => (
          <li key={task.id}>
            <a href={`/tasks/${task.id}`} tre:nav>{task.title}</a>
          </li>
        ))}
      </ul>
    </main>
  );
}
