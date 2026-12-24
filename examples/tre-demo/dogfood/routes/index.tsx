export const taskBoardrouteLoader = routeLoader$(() => {
  throw new Error("This fixture binds native Rust handlers at serve time");
});
export const taskBoardrouteAction = routeAction$(() => {
  throw new Error("This fixture binds native Rust handlers at serve time");
});

export const TaskBoard = component$((props) => (
  <main>
    <h1>Task Board</h1>
    <form method="post">
      <label for="task-title-input">Task title</label>
      <input id="task-title-input" name="title" />
      <button type="submit">Add task</button>
    </form>
    {props.error && <p role="alert">{props.error}</p>}
    <ul id="tasks">
      {props.tasks.map((task) => (
        <li key={task.id}>
          <a href={`/tasks/${task.id}`}>{task.title}</a>
        </li>
      ))}
    </ul>
  </main>
));
