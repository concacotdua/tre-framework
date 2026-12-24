import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { chromiumTransfer } from "./chromium-metrics.mjs";

const require = createRequire(new URL("./qwik/package.json", import.meta.url));
const { chromium } = require("playwright");
const [target, address, protocolPath] = process.argv.slice(2);
const base = new URL(address);
const tre = target === "tre";
const statsUrl = new URL(tre ? "/_bench/queries" : "/bench-queries", base);
const samples = Number(process.env.TRE_CART_BROWSER_SAMPLES ?? 9);
const lineSelector = '[data-tre-region="cart-line"][data-tre-key="1"]';
const summarySelector = '[data-tre-region="cart-summary"]';
const cents = (text) => Number(text.replace(/[^0-9]/g, ""));
const money = (value) => `$${(value / 100).toFixed(2)}`;

async function queries() {
  const response = await fetch(statsUrl);
  assert.equal(response.status, 200);
  return response.json();
}

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  for (const [mode, count] of [["native", 1], ["enhanced", samples], ["capture", 1]]) {
    const javaScriptEnabled = mode !== "native";
    for (let sample = 1; sample <= count; sample++) {
      const cart = String(mode === "capture" ? 30 : sample);
      const path = `/carts/${cart}`;
      const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
      try {
        const page = await context.newPage();
        page.setDefaultTimeout(10000);
        const errors = [];
        page.on("pageerror", (error) => errors.push(error.message));
        const transfer = await chromiumTransfer(context, page);
        assert.equal((await page.goto(new URL(path, base).href)).status(), 200);
        if (javaScriptEnabled && !tre) await page.locator('[data-cart-ready="yes"]').waitFor();
        const initial = await transfer();
        assert.ok(initial.documentBytes > 0);
        const line = page.locator(lineSelector);
        const summary = page.locator(summarySelector);
        const revision = await line.getAttribute("data-tre-revision");
        const oldQuantity = Number(await line.getByLabel("Quantity").inputValue());
        const quantity = oldQuantity % 9 + 1;
        const total = cents(await summary.locator("output").textContent());
        const expectedTotal = money(total + (quantity - oldQuantity) * 1050);
        const expectedLine = money(quantity * 1050);
        const identity = new URLSearchParams({ cart, item: "1", revision, quantity: String(quantity) });
        if (javaScriptEnabled) {
          await page.evaluate(({ lineSelector, summarySelector, expectedTotal, expectedLine }) => {
            const output = (selector) => document.querySelector(`${selector} output`)?.textContent;
            window.cartSavedMs = new Promise((resolve) => {
              document.addEventListener("submit", () => {
                const start = performance.now();
                const observer = new MutationObserver(() => {
                  if (output(lineSelector) === expectedLine && output(summarySelector) === expectedTotal) {
                    observer.disconnect();
                    resolve(performance.now() - start);
                  }
                });
                observer.observe(document.body, { childList: true, characterData: true, subtree: true });
              }, { once: true, capture: true });
            });
          }, { lineSelector, summarySelector, expectedTotal, expectedLine });
        }
        const before = await queries();
        const requests = [];
        page.on("request", (request) => {
          if (["document", "fetch", "xhr"].includes(request.resourceType())) requests.push(request.method());
        });
        const post = page.waitForResponse((response) => response.request().method() === "POST");
        await line.getByLabel("Quantity").fill(String(quantity));
        await line.getByRole("button", { name: "Save quantity" }).click();
        const response = await post;
        assert.equal(response.status(), javaScriptEnabled ? 200 : 303);
        await summary.getByText(expectedTotal, { exact: true }).waitFor();
        assert.equal(await line.locator("output").textContent(), expectedLine);
        const after = await queries();
        const sql = { selects: after.selects - before.selects, updates: after.updates - before.updates };
        assert.deepEqual(sql, { selects: javaScriptEnabled ? 0 : 1, updates: 1 });
        assert.deepEqual(requests, javaScriptEnabled ? ["POST"] : ["POST", "GET"]);
        const saveMs = javaScriptEnabled ? await page.evaluate(() => window.cartSavedMs) : null;
        await response.finished();
        const final = await transfer();
        console.log(JSON.stringify({
          target, mode, sample, ...sql, saveMs, initialWireBytes: initial.totalBytes,
          initialScriptWireBytes: initial.scriptBytes, saveWireBytes: final.totalBytes - initial.totalBytes,
        }));

        if (mode === "capture") {
          const request = response.request();
          const headers = await request.allHeaders();
          const allowed = Object.fromEntries(Object.entries(headers).filter(([name]) =>
            name === "accept" || name === "content-type" || name.startsWith("next-") || name.startsWith("x-")));
          await writeFile(protocolPath, JSON.stringify({
            cart, path: new URL(request.url()).pathname + new URL(request.url()).search,
            headers: allowed, body: request.postData(), fields: String(identity),
          }));
        }
        if (mode !== "enhanced" || sample === 1) {
          await page.reload();
          await summary.getByText(expectedTotal, { exact: true }).waitFor();
          assert.equal(await line.locator("output").textContent(), expectedLine);
        }
        assert.deepEqual(errors, []);
      } finally { await context.close(); }
    }
  }
} finally { await browser.close(); }
