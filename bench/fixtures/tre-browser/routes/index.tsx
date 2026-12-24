export async function post(ctx: any) {
  ctx.form.text("title", { min: 1, max: 80 });
  return ctx.redirect("/done");
}

export default function BrowserContracts() {
  const clicks = signal(0);
  return (
    <main>
      <h1>Browser contracts</h1>
      <form method="post" tre:enhance>
        <label for="title">Title</label>
        <input id="title" name="title" />
        <button type="submit" name="intent" value="save">Save</button>
      </form>
      <a href="/slow" tre:nav>Slow route</a>
      <a href="/done" tre:nav>Done route</a>
      <button type="button" onClick$={() => { clicks.value++; }}>Clicks: {clicks}</button>
      <button type="button" onClick$={() => {
        clicks.value++;
        const label = "Tre 🌿"; throw new Error(label);
      }}>Throw from handler</button>
    </main>
  );
}
