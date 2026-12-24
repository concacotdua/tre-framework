export async function get(ctx: { params: Record<string, string> }) {
  return { id: ctx.params.id, title: "Publish release notes" };
}

export default function TaskDetail(props: Awaited<ReturnType<typeof get>>) {
  return (
    <main>
      <h1>{props.title}</h1>
      <p>Task #{props.id}</p>
      <a href="/" tre:nav>Back to tasks</a>
    </main>
  );
}
