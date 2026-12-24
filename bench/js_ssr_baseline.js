// Equivalent Qwik/Node-style SSR baseline on Bun.serve (HTML template + JSON.stringify snapshot)
const port = Number(process.env.PORT ?? 0);

const server = Bun.serve({
  port,
  hostname: process.env.HOST ?? "127.0.0.1",
  fetch() {
    const state = { refs: { "0": 42 }, objs: ["42"] };
    const html = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>JS SSR Baseline</title></head><body><div q:container="paused"><main class="container"><h1>JS SSR Baseline</h1><button on:click="./chunk.js#inc[0]">Clicks: <span>${state.refs["0"]}</span></button></main><script type="qwik/json">${JSON.stringify(state)}</script></div></body></html>`;
    return new Response(html, {
      headers: { "content-type": "text/html; charset=utf-8" },
    });
  },
});

console.log(`JS_BASELINE_PORT=${server.port}`);
