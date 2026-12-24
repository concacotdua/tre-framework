export const taskBoardrouteLoader = routeLoader$(() => {
  throw new Error("This fixture binds native Rust handlers at serve time");
});

export const TaskDetail = component$((props) => (
  <main>
    <nav><a href="/">Tasks</a></nav>
    <h1 id="task-title">{props.title}</h1>
    <p id="task-id">{props.id}</p>
  </main>
));
