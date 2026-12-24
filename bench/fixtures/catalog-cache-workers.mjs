import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const [workerA, workerB] = process.argv.slice(2).map((base) => new URL(base));
const get = async (base, path) => {
  const response = await fetch(new URL(path, base), { signal: AbortSignal.timeout(3000) });
  assert.equal(response.status, 200);
  return response;
};
const stats = async (base) => (await get(base, "/_bench/catalog")).json();
const html = async (base, path) => (await get(base, path)).text();
const detail = "/products/1";
const unchanged = "/products/2";
const edit = new URL("/admin/products/1", workerB).href;

const before = await html(workerA, detail);
const otherBefore = await html(workerA, unchanged);
const counts = await stats(workerA);
assert.equal(await html(workerA, detail), before);
assert.deepEqual(await stats(workerA), counts);

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  const page = await browser.newPage({ serviceWorkers: "block" });
  await page.goto(edit);
  const oldRevision = await page.locator("[name=revision]").getAttribute("value");
  const title = `Cross-worker catalog ${Date.now()}`;
  const writesBefore = (await stats(workerB)).writes;
  const committed = Promise.withResolvers();
  await page.route(edit, async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    try {
      const response = await route.fetch({ maxRedirects: 0 });
      assert.equal(response.status(), 200);
      assert.ok((await response.text()).includes(title));
      await route.abort("connectionreset");
      committed.resolve();
    } catch (error) { committed.reject(error); }
  });
  await page.getByLabel("Product name").fill(title);
  const lost = page.waitForEvent("requestfailed", (request) => request.url() === edit && request.method() === "POST");
  await page.getByRole("button", { name: "Save product" }).click();
  await Promise.all([lost, committed.promise]);

  const fresh = await html(workerA, detail);
  assert.ok(fresh.includes(title));
  assert.ok(fresh.includes(`data-revision="${BigInt(oldRevision) + 1n}"`));
  assert.equal(await html(workerA, unchanged), otherBefore);
  const warmed = await stats(workerA);
  assert.equal(warmed.reads - counts.reads, 1);
  assert.equal(warmed.renders - counts.renders, 1);
  assert.equal((await stats(workerB)).writes - writesBefore, 1);

  const retry = await page.request.post(edit, {
    headers: { origin: workerB.origin, "x-tre-partial": "1" }, form: { revision: oldRevision, title },
  });
  assert.equal(retry.status(), 409);
  assert.equal((await stats(workerB)).writes - writesBefore, 2);
  assert.equal(await html(workerA, detail), fresh);
  assert.deepEqual(await stats(workerA), warmed);
  console.log(JSON.stringify({ type: "cross-worker-cache", driver: process.env.GIONG_DRIVER, pass: true,
    freshOnFirstRead: true, unaffectedRegionStayedHot: true, responseLostAfterCommit: true,
    staleRetryStatus: retry.status(), sqlAttempts: 2, committedWrites: 1 }));
} finally { await browser.close(); }
