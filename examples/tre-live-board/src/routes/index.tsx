import { LiveRegion } from "@tre/live";
import { Button, Card, Field, Form } from "@tre/ui";

export async function get(ctx) {
  const tasks = await ctx.pg.query("SELECT id, title FROM live_board_tasks ORDER BY id DESC LIMIT 40", []);
  return { tasks };
}

export async function post(ctx) {
  const title = (ctx.form.all().title ?? "").trim();
  if (!title || title.length > 80) {
    return { status: 422, errors: { title: "Enter a task with 1–80 characters." } };
  }
  await ctx.pg.execute(
    "WITH changed AS (INSERT INTO live_board_tasks (title) VALUES ($1) RETURNING id) SELECT pg_notify('tre_live','board:main') FROM changed",
    [title],
  );
  return ctx.redirect("/");
}

export default function LiveBoard(props) {
  return <main>
    <h1>Live task board</h1>
    <Card title="New task">
      <Form>
        <Field name="title" label="Task title" required maxLength={80} />
        <Button>Add task</Button>
      </Form>
    </Card>
    <LiveRegion id="task-list" topic="board:main" fallbackRefresh={30}>
      <h2>Latest tasks</h2>
      <ul>{props.tasks.map(task => <li key={task.id}>{task.title}</li>)}</ul>
    </LiveRegion>
    <noscript><p><a href="/">Refresh the task list now</a></p></noscript>
  </main>;
}
