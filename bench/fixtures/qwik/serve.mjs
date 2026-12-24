import { render } from "./server/entry.ssr.js";

const server = Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.PORT ?? 8082),
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === "/") {
      const result = await render();
      return new Response(result.html, { headers: { "content-type": "text/html; charset=utf-8" } });
    }
    if (/^\/build\/[\w.-]+$/.test(path)) {
      const file = Bun.file(new URL(`./dist${path}`, import.meta.url));
      if (await file.exists()) return new Response(file);
    }
    return new Response("Not found", { status: 404 });
  },
});
console.log(`Qwik SSR listening on ${server.url}`);
