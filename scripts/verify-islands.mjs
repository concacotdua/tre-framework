import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer, request } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

const [executable, playwrightModule] = process.argv.slice(2);
assert.ok(executable && playwrightModule,
  "Usage: node scripts/verify-islands.mjs <tre-cli> <playwright/index.mjs>");
const { chromium, firefox, webkit } = await import(pathToFileURL(resolve(playwrightModule)));
const cli = resolve(executable);
const scratch = await mkdtemp(join(tmpdir(), "tre-islands-"));
const app = join(scratch, "app");
const host = "127.0.0.1";

async function listen(server) {
  server.listen(0, host);
  await once(server, "listening");
  return server.address().port;
}

const modes = ["load", "idle", "spa", "visible"];
let tre, exit, proxy, serverLog = "";
try {
  execFileSync(cli, ["init", app, "--template", "minimal"]);
  const routes = join(app, "src/routes");
  const island = (mode) => `<tre-island id="${mode}" client:${mode}="/counter.js">Fallback ${mode}</tre-island>`;
  await writeFile(join(routes, "index.tsx"), `import "./island.css";
    export default function Home() {
      return <main><h1>Tre islands</h1>
        ${modes.slice(0, -1).map(island).join("\n")}
        <div class="gap"></div>
        ${island("visible")}
      </main>
    }`);
  await writeFile(join(routes, "island.css"), ".gap { height: 180vh; } tre-island { display: block; }");
  await mkdir(join(routes, "plain"));
  await writeFile(join(routes, "plain/index.tsx"), 'export default function Plain() { return <h1>Plain HTML</h1>; }');
  execFileSync(cli, ["build"], { cwd: app, stdio: "inherit" });

  const reservation = createServer();
  const backend = await listen(reservation);
  await new Promise((done) => reservation.close(done));
  tre = spawn(cli, ["serve", "dist", `${host}:${backend}`], {
    cwd: app, env: { ...process.env, TRE_WORKERS: "1" }, stdio: ["ignore", "ignore", "pipe"],
  });
  exit = once(tre, "exit");
  tre.stderr.on("data", (chunk) => { serverLog += chunk; });
  let ready = false;
  for (let i = 0; i < 70 && !ready; i++) {
    ready = await fetch(`http://${host}:${backend}/_tre/health`).then((res) => res.ok, () => false);
    if (!ready) await delay(100);
  }
  assert.ok(ready, serverLog);

  proxy = createServer((req, res) => {
    if (req.url === "/counter.js") {
      res.setHeader("Content-Type", "text/javascript");
      res.end(`export function mount(host) {
        host.dataset.calls = Number(host.dataset.calls || 0) + 1;
        host.textContent = "Mounted " + host.id;
      }`);
      return;
    }
    const upstream = request({ hostname: host, port: backend, path: req.url, method: req.method, headers: req.headers }, (reply) => {
      res.writeHead(reply.statusCode, reply.headers);
      reply.pipe(res);
    });
    upstream.on("error", () => { res.writeHead(502); res.end(); });
    req.pipe(upstream);
  });
  const origin = `http://${host}:${await listen(proxy)}`;
  for (const [name, engine] of Object.entries({ chromium, firefox, webkit })) {
    const browser = await engine.launch();
    try {
      for (const javaScriptEnabled of [false, true]) {
        const page = await browser.newPage({ javaScriptEnabled });
        page.setDefaultTimeout(5000);
        try {
          const fetched = [];
          const errors = [];
          page.on("request", (req) => fetched.push(new URL(req.url()).pathname));
          page.on("pageerror", (error) => errors.push(error.message));
          assert.equal((await page.goto(origin)).status(), 200);
          assert.equal(await page.locator("script[data-tre-island-runtime]").count(), 1);
          if (javaScriptEnabled) {
            for (const mode of modes.slice(0, -1)) await page.getByText(`Mounted ${mode}`, { exact: true }).waitFor();
            assert.equal(await page.locator("#visible").textContent(), "Fallback visible");
            await page.locator("#visible").scrollIntoViewIfNeeded();
            await page.getByText("Mounted visible", { exact: true }).waitFor();
            for (const mode of modes) assert.equal(await page.locator(`#${mode}`).getAttribute("data-calls"), "1");
            assert.equal(fetched.filter((path) => path === "/counter.js").length, 1);
            assert.deepEqual(errors, []);
          } else {
            for (const mode of modes) assert.equal(await page.locator(`#${mode}`).textContent(), `Fallback ${mode}`);
            assert.equal(fetched.includes("/counter.js"), false);
          }
          await page.goto(origin + "/plain");
          assert.equal(await page.locator("script[data-tre-island-runtime]").count(), 0);
          console.log(`PASS ${name} JS ${javaScriptEnabled ? "on" : "off"}: islands load, visible, idle and spa`);
        } finally {
          await page.close();
        }
      }
    } finally {
      await browser.close();
    }
  }
} finally {
  if (proxy) await new Promise((done) => proxy.close(done));
  if (tre) {
    tre.kill();
    await exit;
  }
  await rm(scratch, { recursive: true, force: true });
}
