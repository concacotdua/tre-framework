import { component$ } from "@builder.io/qwik";
import { routeLoader$ } from "@builder.io/qwik-city";
import { getTask } from "../../../tasks.server";

export const useTask = routeLoader$(async ({ params, error }) => {
  const id = params.id;
  if (!/^\d{1,19}$/.test(id) || BigInt(id) > 9223372036854775807n) {
    throw error(404, "Task not found");
  }
  const task = await getTask(id);
  if (!task) throw error(404, "Task not found");
  return task;
});

export default component$(() => {
  const { value: task } = useTask();
  return (
    <main>
      <nav><a href="/">Tasks</a></nav>
      <h1 id="task-title">{task.title}</h1>
      <p id="task-id">{task.id}</p>
    </main>
  );
});
