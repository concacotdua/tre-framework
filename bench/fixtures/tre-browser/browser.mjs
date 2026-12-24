import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { cp, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright-core";

const here = dirname(fileURLToPath(import.meta.url));
const cli = process.env.TRE_CLI ?? join(here, "../../../target/debug/tre-cli");
const site = await realpath(await mkdtemp(join(tmpdir(), "tre-browser-")));
const routes = join(site, "routes");
const dist = join(site, "dist");
const processes = [];
const scenarios = { chromium, firefox, webkit };
const engines = process.argv.slice(2);
const sourcePath = join(routes, "index.tsx");

async function start(args, env) {
  const socket = createServer().listen(0, "127.0.0.1");
  await once(socket, "listening");
  const address = `127.0.0.1:${socket.address().port}`;
  await new Promise((resolve, reject) => socket.close(error => error ? reject(error) : resolve()));
  const origin = `http://${address}`;
  const child = spawn(cli, [...args, address], { env: { ...process.env, ...env } });
  processes.push(child);
  child.stdout.resume();
  let log = "";
  child.stderr.on("data", chunk => { log = (log + chunk).slice(-6000); });
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error(`Tre failed to bind ${origin}\n${log}`)), 10000);
    child.once("error", error => { clearTimeout(timer); reject(error); });
    child.once("exit", (code, signal) => {
      clearTimeout(timer);
      reject(Error(`Tre exited (${code ?? signal})\n${log}`));
    });
    child.stderr.on("data", () => {
      if (log.includes(`listening on ${origin}`)) { clearTimeout(timer); resolve(); }
    });
  });
  return origin;
}

async function stop(child) {
  if (child.exitCode !== null || child.signalCode !== null || !child.pid) return;
  const exited = once(child, "exit");
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), 2000);
  try { await exited; } finally { clearTimeout(timer); }
}

const heading = (page, name) => page.getByRole("heading", { name, exact: true }).waitFor();

async function verifyForm(browser, origin, javaScriptEnabled) {
  const context = await browser.newContext({ javaScriptEnabled });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    const posts = [];
    page.on("request", request => { if (request.method() === "POST") posts.push(request); });
    await page.goto(origin);
    await heading(page, "Browser contracts");
    if (javaScriptEnabled) {
      await page.getByRole("button", { name: "Clicks: 0" }).click();
      await page.getByRole("button", { name: "Clicks: 1" }).waitFor();
      let failures = 0;
      const failPost = async route => {
        if (route.request().method() !== "POST") return route.continue();
        failures++;
        await route.fulfill({ status: 503, json: { detail: "Try again later" } });
      };
      await page.route(origin + "/", failPost);
      await page.getByLabel("Title").fill("Draft 🌿");
      await page.getByRole("button", { name: "Save" }).click();
      await page.locator("[data-tre-form-notice]").waitFor();
      assert.equal(await page.getByLabel("Title").inputValue(), "Draft 🌿");
      assert.equal(page.url(), origin + "/");
      assert.equal(failures, 1);
      assert.equal(posts.length, 1);
      await page.unroute(origin + "/", failPost);
      posts.length = 0;
    }
    await page.getByLabel("Title").fill("Cây tre 🌿");
    await page.getByRole("button", { name: "Save" }).click();
    await heading(page, "Done");
    assert.equal(page.url(), origin + "/done");
    assert.equal(posts.length, 1);
    assert.equal(await posts[0].headerValue("x-tre-partial"), javaScriptEnabled ? "1" : null);
    assert.deepEqual(Object.fromEntries(new URLSearchParams(posts[0].postData())),
      { title: "Cây tre 🌿", intent: "save" });
    await page.getByRole("link", { name: "Back to form" }).click();
    await heading(page, "Browser contracts");
  } finally { await context.close(); }
}

async function verifyNavigation(browser, origin) {
  const context = await browser.newContext();
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    await page.goto(origin);
    await page.evaluate(() => { window.sameDocument = true; });
    let release;
    const hold = new Promise(resolve => { release = resolve; });
    await page.route(origin + "/slow", async route => {
      await hold;
      await route.continue().catch(() => {});
    });
    try {
      await Promise.all([
        page.waitForRequest(request => request.url() === origin + "/slow" && request.headers()["x-tre-partial"] === "1"),
        page.getByRole("link", { name: "Slow route" }).click(),
      ]);
      await page.getByRole("link", { name: "Done route" }).click();
      await heading(page, "Done");
      release();
      await page.unrouteAll({ behavior: "wait" });
      assert.equal(page.url(), origin + "/done");
      assert.equal(await page.evaluate(() => window.sameDocument), true);
      assert.equal(await page.evaluate(() => document.activeElement?.tagName), "MAIN");
      await page.goBack();
      await heading(page, "Browser contracts");
      assert.equal(page.url(), origin + "/");
      await page.goForward();
      await heading(page, "Done");
      assert.equal(page.url(), origin + "/done");
    } finally { release(); }
  } finally { await context.close(); }
}

async function verifyEditor(browser, origin, releaseOrigin, expectedLine, originalSource) {
  const context = await browser.newContext();
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    await page.goto(origin);
    await page.getByRole("button", { name: "Tre dev tools" }).click();
    const mapped = page.waitForResponse(response => response.url().startsWith(origin + "/_tre/dev-source?") && response.ok());
    await page.getByRole("button", { name: "Throw from handler" }).click();
    await page.getByText("Handler error", { exact: true }).waitFor();
    const response = await mapped;
    const frame = await response.json();
    assert.equal(frame.file, "index.tsx");
    assert.equal(frame.line, expectedLine);
    const text = originalSource.split("\n")[expectedLine - 1];
    assert.ok(frame.column >= text.indexOf("throw") + 1 && frame.column <= text.indexOf("Error") + 6, JSON.stringify(frame));
    assert.equal(response.headers()["cache-control"], "no-store");
    await page.getByText(`index.tsx:${frame.line}:${frame.column}`, { exact: true }).click();
    const editor = page.getByRole("link", { name: "Open in VS Code" });
    const href = `vscode://file${sourcePath.split("/").map(encodeURIComponent).join("/")}:${frame.line}:${frame.column}`;
    assert.equal(await editor.getAttribute("href"), href);
    await editor.evaluate(link => link.addEventListener("click", event => {
      event.preventDefault();
      link.dataset.clicked = "yes";
    }, { once: true }));
    await editor.click();
    assert.equal(await editor.getAttribute("data-clicked"), "yes");

    const sourceEndpoint = new URL(response.url());
    const asset = sourceEndpoint.searchParams.get("path");
    const mapResponse = await context.request.get(origin + asset + ".map");
    assert.equal(mapResponse.status(), 404);
    const privateResponse = await context.request.get(releaseOrigin + sourceEndpoint.pathname + sourceEndpoint.search);
    assert.equal(privateResponse.status(), 404);

    // A map from the last successful generation must not point into edited lines.
    await writeFile(sourcePath, "\n" + originalSource);
    try {
      assert.equal((await context.request.get(response.url())).status(), 404);
    } finally {
      await writeFile(sourcePath, originalSource);
    }
  } finally { await context.close(); }
}

try {
  await cp(join(here, "routes"), routes, { recursive: true });
  const source = await readFile(sourcePath, "utf8");
  const expectedLine = source.split("\n").findIndex(line => line.includes("throw new Error")) + 1;
  assert.ok(expectedLine > 0);
  execFileSync(cli, ["build", routes, dist], { stdio: "inherit" });
  const release = await start(["serve", dist], { TRE_DEV_INDICATOR: "0" });
  const dev = await start(["dev", routes], { TRE_DEV_INDICATOR: "1" });
  for (const engine of engines.length ? engines : Object.keys(scenarios)) {
    assert.ok(scenarios[engine], `Unknown browser ${engine}`);
    const browser = await scenarios[engine].launch();
    try {
      await verifyForm(browser, release, false);
      await verifyForm(browser, release, true);
      await verifyNavigation(browser, release);
      await verifyEditor(browser, dev, release, expectedLine, source);
      console.log(`${engine} ${browser.version()}: native/enhanced forms, navigation, and TSX editor link passed`);
    } finally { await browser.close(); }
  }
} finally {
  await Promise.all(processes.map(stop));
  await rm(site, { recursive: true, force: true });
}
