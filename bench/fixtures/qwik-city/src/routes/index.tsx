import { component$ } from "@builder.io/qwik";
import { Form, routeAction$, routeLoader$ } from "@builder.io/qwik-city";
import { createTask, listTasks } from "../tasks.server";

export const useTasks = routeLoader$(() => listTasks());

export const useCreateTask = routeAction$(async (fields, event) => {
  const title = typeof fields.title === "string" ? fields.title.trim() : "";
  if (!title || [...title].length > 80) {
    return event.fail(422, { message: "Enter a task title between 1 and 80 characters." });
  }
  await createTask(title);
  throw event.redirect(303, "/");
});

export default component$(() => {
  const tasks = useTasks();
  const action = useCreateTask();
  return (
    <main>
      <h1>Task Board</h1>
      <Form action={action} reloadDocument>
        <label for="task-title-input">Task title</label>
        <input id="task-title-input" name="title" />
        <button type="submit">Add task</button>
      </Form>
      {action.value?.message && <p role="alert">{action.value.message}</p>}
      <ul id="tasks">
        {tasks.value.map((task) => (
          <li key={task.id}><a href={`/tasks/${task.id}`}>{task.title}</a></li>
        ))}
      </ul>
    </main>
  );
});
