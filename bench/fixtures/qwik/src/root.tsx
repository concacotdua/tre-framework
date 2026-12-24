import { component$, useSignal } from "@builder.io/qwik";

export const BenchPage = component$(() => {
  const count = useSignal(42);
  return (
    <main>
      <h1>Resumable Counter</h1>
      <button id="inc" onClick$={() => { count.value++; }}>Increment</button>
      <button id="dec" onClick$={() => { count.value--; }}>Decrement</button>
      <output id="count">{count.value}</output>
    </main>
  );
});
