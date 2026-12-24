import { createServer } from "node:http";
import { createQwikCity } from "@builder.io/qwik-city/middleware/node";
import qwikCityPlan from "@qwik-city-plan";

import render from "./entry.ssr";

const { router, notFound, staticFile } = createQwikCity({ render, qwikCityPlan });
const port = Number(process.env.PORT ?? 8092);
createServer((req, res) => {
  staticFile(req, res, () => router(req, res, () => notFound(req, res, () => {})));
}).listen(port, "127.0.0.1", () => {
  console.log(`Qwik City Task Board on http://127.0.0.1:${port}`);
});
