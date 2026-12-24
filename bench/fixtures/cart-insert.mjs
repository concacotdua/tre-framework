import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const [address, nativeCart, enhancedCart] = process.argv.slice(2);
const base = new URL(address);
const patchType = "application/vnd.tre.regions+html";
const lines = 'div[data-tre-region="cart-line"]';
const line = (page, key) => page.locator(`${lines}[data-tre-key="${key}"]`);
const summary = (page) => page.locator('[data-tre-region="cart-summary"]');
const queries = async () => (await fetch(new URL("/_bench/queries", base))).json();

async function submitAdd(page, cartUrl, key) {
  await page.getByLabel("Product ID").fill(String(key));
  const posted = page.waitForResponse((response) =>
    response.url() === `${cartUrl}/add` && response.request().method() === "POST");
  await page.getByRole("button", { name: "Add product" }).click();
  return posted;
}

async function remove(page, key, total) {
  await line(page, key).getByRole("button", { name: "Remove item" }).click();
  await line(page, key).waitFor({ state: "detached" });
  await summary(page).getByText(total, { exact: true }).waitFor();
}

async function assertCart(page, keys, total) {
  await summary(page).getByText(total, { exact: true }).waitFor();
  assert.deepEqual(await page.locator(lines).evaluateAll((rows) =>
    rows.map((row) => Number(row.getAttribute("data-tre-key")))), keys);
}

async function measureAdd(page, cartUrl, enhanced) {
  const product = 3;
  const before = await queries();
  const requests = [];
  const record = (request) => {
    if ([cartUrl, `${cartUrl}/add`].includes(request.url())) requests.push(request.method());
  };
  page.on("request", record);
  const response = await submitAdd(page, cartUrl, product);
  assert.equal(response.status(), enhanced ? 200 : 303);
  await line(page, product).waitFor();
  await assertCart(page, [1, 2, 3], "$33.00");
  page.off("request", record);
  assert.deepEqual(requests, enhanced ? ["POST"] : ["POST", "GET"]);
  const after = await queries();
  const selects = after.selects - before.selects;
  const updates = after.updates - before.updates;
  assert.equal(selects, enhanced ? 0 : 1);
  assert.equal(updates, 1);
  let patch = "";
  if (enhanced) {
    assert.ok(response.headers()["content-type"].startsWith(patchType));
    patch = await response.text();
    assert.match(patch, /<div data-tre-region="cart-line" data-tre-key="3" data-tre-revision="\d+" data-tre-insert>/);
    assert.equal([...patch.matchAll(/data-tre-region=/g)].length, 2);
    assert.equal(await page.locator("[data-tre-insert]").count(), 0);
  } else {
    assert.equal(response.headers().location, new URL(cartUrl).pathname);
  }
  console.log(JSON.stringify({ action: "insert", enhanced, requests, selects, updates,
    patchBytes: enhanced ? Buffer.byteLength(patch) : null }));
  return patch;
}

async function exerciseEnhanced(page, context, cartUrl, firstPatch) {
  const addUrl = `${cartUrl}/add`;
  const revision = await summary(page).getAttribute("data-tre-revision");
  const submitDirect = (item, version) => context.request.post(addUrl, {
    headers: { origin: base.origin, "x-tre-partial": "1" },
    form: { item: String(item), revision: version },
  });
  assert.equal((await submitDirect(3, revision)).status(), 409);
  assert.equal((await submitDirect(4, "1000000")).status(), 409);
  await assertCart(page, [1, 2, 3], "$33.00");

  await remove(page, 3, "$21.50");
  await page.route(addUrl, (route) => route.fulfill({
    status: 200, contentType: patchType, body: firstPatch,
  }), { times: 1 });
  await submitAdd(page, cartUrl, 3);
  await page.waitForFunction(() => !document.querySelector("form[aria-busy]"));
  await assertCart(page, [1, 2], "$21.50");
  assert.equal(await summary(page).locator("[data-tre-form-notice]").count(), 0);

  const committed = Promise.withResolvers();
  const release = Promise.withResolvers();
  await page.route(addUrl, async (route) => {
    try {
      const response = await route.fetch();
      assert.equal(response.status(), 200);
      committed.resolve();
      await release.promise;
      await route.fulfill({ response });
    } catch (error) { committed.reject(error); }
  }, { times: 1 });
  const before = await queries();
  const pending = submitAdd(page, cartUrl, 3);
  try {
    let timer;
    try {
      await Promise.race([committed.promise, pending.then(() => {
        throw new Error("The insert response was not held");
      }), new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("Insert did not commit")), 10_000);
      })]);
    } finally { clearTimeout(timer); }
    await remove(page, 2, "$22.00");
    await assertCart(page, [1], "$22.00");
  } finally { release.resolve(); }
  assert.equal((await pending).status(), 200);
  await line(page, 3).waitFor();
  await assertCart(page, [1, 3], "$22.00");
  const after = await queries();
  assert.equal(after.selects - before.selects, 0);
  assert.equal(after.updates - before.updates, 2);

  assert.equal((await page.reload()).status(), 200);
  await assertCart(page, [1, 3], "$22.00");
  assert.equal((await submitAdd(page, cartUrl, 2)).status(), 200);
  await assertCart(page, [1, 2, 3], "$33.00");
  for (const [key, total] of [[1, "$22.50"], [2, "$11.50"], [3, "$0.00"]]) {
    await remove(page, key, total);
  }
  await summary(page).getByText("Your cart is empty.").waitFor();
  assert.equal((await submitAdd(page, cartUrl, 4)).status(), 200);
  await assertCart(page, [4], "$12.00");
  assert.equal(await summary(page).getByText("Your cart is empty.").count(), 0);
  assert.equal((await page.reload()).status(), 200);
  await assertCart(page, [4], "$12.00");
  console.log(JSON.stringify({ duplicate: 409, stale: 409, staleInsertIgnored: true,
    delayedInsert: "row applied, newer total retained", enhancedMiddleInsert: true, insertIntoEmpty: true }));
}

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  for (const [enhanced, id] of [[false, nativeCart], [true, enhancedCart]]) {
    const cartUrl = new URL(`/carts/${id}`, base).href;
    const context = await browser.newContext({ javaScriptEnabled: enhanced, serviceWorkers: "block" });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));
      assert.equal((await page.goto(cartUrl)).status(), 200);
      await assertCart(page, [1, 2], "$21.50");
      const firstPatch = await measureAdd(page, cartUrl, enhanced);
      if (enhanced) await exerciseEnhanced(page, context, cartUrl, firstPatch);
      assert.deepEqual(errors, []);
    } finally { await context.close(); }
  }
} finally { await browser.close(); }
