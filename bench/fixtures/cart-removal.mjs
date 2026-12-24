import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const [address, nativeCart, enhancedCart] = process.argv.slice(2);
const base = new URL(address);
const patchType = "application/vnd.tre.regions+html";
const line = (page, key) => page.locator(`div[data-tre-region="cart-line"][data-tre-key="${key}"]`);
const summary = (page) => page.locator('[data-tre-region="cart-summary"]');
const queries = async () => (await fetch(new URL("/_bench/queries", base))).json();

async function remove(page, cartUrl, key, expectedTotal, enhanced) {
  const removeUrl = `${cartUrl}/remove`;
  const before = await queries();
  const requests = [];
  const record = (request) => {
    if ([cartUrl, removeUrl].includes(request.url())) requests.push(request.method());
  };
  page.on("request", record);
  const posted = page.waitForResponse((response) => response.url() === removeUrl && response.request().method() === "POST");
  await line(page, key).getByRole("button", { name: "Remove item" }).click();
  const response = await posted;
  assert.equal(response.status(), enhanced ? 200 : 303);
  await summary(page).getByText(expectedTotal, { exact: true }).waitFor();
  await line(page, key).waitFor({ state: "detached" });
  page.off("request", record);
  assert.deepEqual(requests, enhanced ? ["POST"] : ["POST", "GET"]);
  const after = await queries();
  const selects = after.selects - before.selects;
  const updates = after.updates - before.updates;
  assert.equal(selects, enhanced ? 0 : 1);
  assert.equal(updates, 1);
  let patchBytes = null;
  if (enhanced) {
    assert.ok(response.headers()["content-type"].startsWith(patchType));
    const html = await response.text();
    assert.match(html, new RegExp(`<template data-tre-region="cart-line" data-tre-key="${key}" data-tre-revision="\\d+" data-tre-remove></template>`));
    assert.equal([...html.matchAll(/data-tre-region=/g)].length, 2);
    patchBytes = Buffer.byteLength(html);
    assert.equal(await page.locator("h1").evaluate((heading) => document.activeElement === heading), true);
  } else {
    assert.equal(response.headers().location, new URL(cartUrl).pathname);
  }
  console.log(JSON.stringify({ action: "remove", enhanced, key, requests, selects, updates, patchBytes }));
}

async function checkEmpty(page) {
  await summary(page).getByText("Your cart is empty.", { exact: true }).waitFor();
  assert.equal(await summary(page).locator("output").textContent(), "$0.00");
  assert.equal(await page.locator('div[data-tre-region="cart-line"]').count(), 0);
  assert.equal((await page.reload()).status(), 200);
  await summary(page).getByText("Your cart is empty.", { exact: true }).waitFor();
  assert.equal(await summary(page).locator("output").textContent(), "$0.00");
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
      assert.equal(await summary(page).locator("output").textContent(), "$21.50");
      if (!enhanced) {
        await remove(page, cartUrl, 2, "$10.50", false);
      } else {
        const oldLine = await line(page, 2).evaluate((region) => region.outerHTML);
        const held = Promise.withResolvers();
        const release = Promise.withResolvers();
        await page.route(cartUrl, async (route) => {
          if (route.request().method() !== "POST") return route.continue();
          try {
            const response = await route.fetch();
            assert.equal(response.status(), 200);
            held.resolve();
            await release.promise;
            await route.fulfill({ response });
          } catch (error) { held.reject(error); }
        });
        try {
          await line(page, 1).getByLabel("Quantity").fill("2");
          await line(page, 1).getByRole("button", { name: "Save quantity" }).click();
          let timer;
          try {
            await Promise.race([held.promise, new Promise((_, reject) => {
              timer = setTimeout(() => reject(new Error("Quantity change did not commit")), 10_000);
            })]);
          } finally { clearTimeout(timer); }
          await remove(page, cartUrl, 2, "$21.00", true);
        } finally { release.resolve(); }
        await line(page, 1).getByText("$21.00", { exact: true }).waitFor();
        assert.equal(await summary(page).locator("output").textContent(), "$21.00");
        await page.unroute(cartUrl);

        const stale = await context.request.post(`${cartUrl}/remove`, {
          headers: { origin: base.origin, "x-tre-partial": "1" },
          form: { item: "2", revision: "1000000" },
        });
        assert.equal(stale.status(), 409);

        const currentLine = await line(page, 1).evaluate((region) => region.outerHTML);
        const removeUrl = `${cartUrl}/remove`;
        await page.route(removeUrl, (route) => route.fulfill({
          status: 200, contentType: patchType, body: currentLine + oldLine,
        }), { times: 1 });
        const stalePatch = page.waitForResponse((response) => response.url() === removeUrl);
        await line(page, 1).getByRole("button", { name: "Remove item" }).click();
        await stalePatch;
        await page.waitForFunction(() => !document.querySelector("form[aria-busy]"));
        assert.equal(await line(page, 2).count(), 0);
        assert.equal(await line(page, 1).locator("[data-tre-form-notice]").count(), 0);
        assert.equal(await summary(page).locator("output").textContent(), "$21.00");
        console.log(JSON.stringify({ staleRemove: 409, outOfOrder: "older total and removed product stayed out" }));
      }
      await remove(page, cartUrl, 1, "$0.00", enhanced);
      await checkEmpty(page);
      assert.deepEqual(errors, []);
    } finally { await context.close(); }
  }
} finally { await browser.close(); }
