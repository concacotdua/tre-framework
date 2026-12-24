import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const base = new URL(process.argv[2]);
const url = (path) => new URL(path, base).href;
const stats = async () => (await fetch(url("/_bench/catalog"))).json();
const publicHtml = async (path) => {
  const response = await fetch(url(path));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("cache-control"), "no-store");
  return response.text();
};

async function versions() {
  return Promise.all(["/catalog", "/products/1", "/products/2"].map(publicHtml));
}

const initial = await stats();
const burst = await Promise.all(Array.from({ length: 20 }, () => publicHtml("/products/3")));
assert.deepEqual(burst, Array(20).fill(burst[0]));
const afterBurst = await stats();
assert.equal(afterBurst.reads - initial.reads, 1);
assert.equal(afterBurst.renders - initial.renders, 1);
const before = await versions();
const warm = await stats();
assert.deepEqual(await versions(), before);
assert.deepEqual(await stats(), warm);
assert.match(before[1], /type="tre\/bin"/);

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  const context = await browser.newContext({ serviceWorkers: "block" });
  const first = await context.newPage();
  const requests = [];
  const errors = [];
  first.on("request", (request) => requests.push(new URL(request.url()).pathname));
  first.on("pageerror", (error) => errors.push(error.message));
  assert.equal((await first.goto(url("/products/1"))).status(), 200);
  assert.deepEqual(await stats(), warm);
  assert.ok(!requests.some((path) => path.startsWith("/_tre/") && path !== "/_tre/kernel.js"));
  assert.equal(await first.locator("output").textContent(), "1");
  await first.getByRole("button", { name: "Increase preview quantity" }).click();
  await first.getByText("2", { exact: true }).waitFor();
  assert.ok(requests.some((path) => path.startsWith("/_tre/") && path !== "/_tre/kernel.js"));
  const second = await context.newPage();
  assert.equal((await second.goto(url("/products/1"))).status(), 200);
  assert.equal(await second.locator("output").textContent(), "1");

  const edit = url("/admin/products/1");
  const editor = await context.newPage();
  editor.on("pageerror", (error) => errors.push(error.message));
  assert.equal((await editor.goto(edit)).status(), 200);
  const oldRevision = await editor.locator("[name=revision]").getAttribute("value");
  const newRevision = (BigInt(oldRevision) + 1n).toString();
  const title = `Catalog ${Date.now()} <first>`;
  await editor.getByLabel("Product name").fill(title);
  const posted = editor.waitForResponse((response) => response.url() === edit && response.request().method() === "POST");
  const counts = await stats();
  const started = performance.now();
  await editor.getByRole("button", { name: "Save product" }).click();
  const saved = await posted;
  const acknowledged = performance.now();
  assert.equal(saved.status(), 200);
  assert.match(saved.headers()["content-type"], /^application\/vnd\.tre\.region\+html/);
  const fresh = await versions();
  const visible = performance.now();
  const after = await stats();
  assert.equal(after.writes - counts.writes, 1);
  assert.equal(after.reads - counts.reads, 2);
  assert.equal(after.renders - counts.renders, 2);
  for (const body of fresh.slice(0, 2)) {
    assert.ok(body.includes(`data-revision="${newRevision}"`));
    assert.ok(body.includes(title.replace("<first>", "&lt;first&gt;")));
  }
  assert.equal(fresh[2], before[2]);
  assert.deepEqual(await versions(), fresh);
  assert.deepEqual(await stats(), after);
  await editor.getByRole("heading", { name: title }).waitFor();
  assert.equal(await editor.locator("[name=revision]").getAttribute("value"), newRevision);
  const rejected = await context.request.post(edit, {
    headers: { origin: base.origin, "x-tre-partial": "1" },
    form: { revision: oldRevision, title: "Do not publish" },
  });
  assert.equal(rejected.status(), 409);
  assert.deepEqual(await versions(), fresh);
  assert.equal((await stats()).reads, after.reads);
  assert.deepEqual(errors, []);
  await context.close();

  const native = await browser.newContext({ javaScriptEnabled: false, serviceWorkers: "block" });
  const page = await native.newPage();
  const nativeEdit = url("/admin/products/2");
  assert.equal((await page.goto(nativeEdit)).status(), 200);
  const nativeTitle = `Catalog ${Date.now()} native`;
  await page.getByLabel("Product name").fill(nativeTitle);
  const redirected = page.waitForResponse((response) => response.url() === nativeEdit && response.request().method() === "POST");
  await page.getByRole("button", { name: "Save product" }).click();
  const response = await redirected;
  assert.equal(response.status(), 303);
  assert.equal(response.headers().location, "/admin/products/2");
  await page.getByRole("heading", { name: nativeTitle }).waitFor();
  assert.ok((await publicHtml("/products/2")).includes(nativeTitle));
  await native.close();
  console.log(JSON.stringify({ driver: process.env.GIONG_DRIVER, type: "correctness", coldBurstRequests: 20,
    coldBurstReads: 1, coldBurstRenders: 1, invalidatedProjections: 2, unaffectedProjections: 1,
    submitToBothFreshMs: +(visible - started).toFixed(3), acknowledgementToBothFreshMs: +(visible - acknowledged).toFixed(3),
    firstReadsAfterSaveWereFresh: true, cachedSnapshotResumed: true, staleWrite: 409, nativeFallback: 303 }));
} finally { await browser.close(); }
