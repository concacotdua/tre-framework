import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const base = new URL(process.argv[2]);
const url = new URL("/carts/1", base).href;
const patchType = "application/vnd.tre.regions+html";
const lineSelector = (id) => `[data-tre-region="cart-line"][data-tre-key="${id}"]`;
const summarySelector = '[data-tre-region="cart-summary"][data-tre-key="1"]';
const cents = (text) => Number(text.replace(/[^0-9]/g, ""));
const money = (value) => `$${(value / 100).toFixed(2)}`;
const changedTo = (value) => value % 9 + 1;
const queries = async () => (await fetch(new URL("/_bench/queries", base))).json();

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  for (const javaScriptEnabled of [false, true]) {
    const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));
      assert.equal((await page.goto(url)).status(), 200);
      const first = page.locator(lineSelector(1));
      const second = page.locator(lineSelector(2));
      const summary = page.locator(summarySelector);
      const total = summary.locator("output");
      const oldTotal = cents(await total.textContent());
      const oldQuantity = Number(await first.getByLabel("Quantity").inputValue());
      const quantity = changedTo(oldQuantity);
      const expectedTotal = oldTotal + (quantity - oldQuantity) * 1050;
      if (javaScriptEnabled) await second.evaluate((node) => node.dataset.preserved = "yes");

      const requests = [];
      const record = (request) => { if (request.url() === url) requests.push(request.method()); };
      const before = await queries();
      page.on("request", record);
      await first.getByLabel("Quantity").fill(String(quantity));
      const posted = page.waitForResponse((res) => res.url() === url && res.request().method() === "POST");
      await first.getByRole("button", { name: "Save quantity" }).click();
      const res = await posted;
      assert.equal(res.status(), javaScriptEnabled ? 200 : 303);
      await summary.getByText(money(expectedTotal), { exact: true }).waitFor();
      assert.equal(await first.locator("output").textContent(), money(quantity * 1050));
      assert.deepEqual(requests, javaScriptEnabled ? ["POST"] : ["POST", "GET"]);
      page.off("request", record);
      const after = await queries();
      assert.equal(after.updates - before.updates, 1);
      assert.equal(after.selects - before.selects, javaScriptEnabled ? 0 : 1);
      let patchBytes = null;
      if (javaScriptEnabled) {
        assert.equal(await second.getAttribute("data-preserved"), "yes");
        assert.ok(res.headers()["content-type"].startsWith(patchType));
        const html = await res.text();
        assert.doesNotMatch(html, /<!doctype|<main/i);
        assert.equal([...html.matchAll(/data-tre-region=/g)].length, 2);
        patchBytes = Buffer.byteLength(html);
      }
      await page.reload();
      await summary.getByText(money(expectedTotal), { exact: true }).waitFor();
      console.log(JSON.stringify({ javaScriptEnabled, requests, patchBytes, selects: after.selects - before.selects, updates: 1 }));

      if (javaScriptEnabled) {
        const firstQuantity = changedTo(quantity);
        const secondOld = Number(await second.getByLabel("Quantity").inputValue());
        const secondQuantity = changedTo(secondOld);
        const concurrentTotal = expectedTotal + (firstQuantity - quantity) * 1050 + (secondQuantity - secondOld) * 1100;
        const firstCommitted = Promise.withResolvers();
        const releaseFirst = Promise.withResolvers();
        await page.route(url, async (route) => {
          if (route.request().method() !== "POST" || new URLSearchParams(route.request().postData()).get("item") !== "1") {
            return route.continue();
          }
          try {
            const firstResponse = await route.fetch();
            assert.equal(firstResponse.status(), 200);
            firstCommitted.resolve();
            await releaseFirst.promise;
            await route.fulfill({ response: firstResponse });
          } catch (error) { firstCommitted.reject(error); }
        });
        try {
          await first.getByLabel("Quantity").fill(String(firstQuantity));
          await first.getByRole("button", { name: "Save quantity" }).click();
          let timer;
          try {
            await Promise.race([firstCommitted.promise, new Promise((_, reject) => {
              timer = setTimeout(() => reject(new Error("The first cart save did not commit")), 10_000);
            })]);
          } finally { clearTimeout(timer); }
          await second.getByLabel("Quantity").fill(String(secondQuantity));
          await second.getByRole("button", { name: "Save quantity" }).click();
          await summary.getByText(money(concurrentTotal), { exact: true }).waitFor();
        } finally { releaseFirst.resolve(); }
        await first.getByText(money(firstQuantity * 1050), { exact: true }).waitFor();
        assert.equal(await second.locator("output").textContent(), money(secondQuantity * 1100));
        assert.equal(await total.textContent(), money(concurrentTotal));
        await page.unroute(url);
        await page.reload();
        assert.equal(await total.textContent(), money(concurrentTotal));
        console.log(JSON.stringify({ outOfOrder: "both rows updated and the newest cart total survived" }));
      }
      assert.deepEqual(errors, []);
    } finally { await context.close(); }
  }
} finally { await browser.close(); }
