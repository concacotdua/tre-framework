import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const [base] = process.argv.slice(2);
assert.ok(base, "Supply the streaming fixture URL");

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  const page = await browser.newPage();
  try {
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.addInitScript(() => {
      // Record DOM milestones in the browser before the first network chunk is parsed.
      window.treStreamingOrder = { shellBeforePanels: false, summaryBeforeHistory: false };
      const observer = new MutationObserver(() => {
        const summary = document.querySelector("#summary-panel");
        const history = document.querySelector("#history-panel");
        if (document.querySelector("h1") && !summary && !history) {
          window.treStreamingOrder.shellBeforePanels = true;
        }
        if (summary && !history) window.treStreamingOrder.summaryBeforeHistory = true;
        if (summary && history) observer.disconnect();
      });
      observer.observe(document, { childList: true, subtree: true });
    });
    const response = await page.goto(base, { waitUntil: "commit" });
    assert.equal(response.status(), 200);
    await page.getByRole("heading", { name: "Streaming order board" }).waitFor();
    const summaryRegion = page.getByRole("region", { name: "Order summary" });
    await summaryRegion.getByRole("heading", { name: "Order summary" }).waitFor();
    await page.waitForFunction(() => {
      const panel = document.querySelector(".order-board .order-panel");
      return panel && getComputedStyle(panel).borderTopStyle === "solid";
    });
    await page.locator("#summary-panel").waitFor();
    assert.equal(await page.locator("#summary-panel").textContent(), "Fast <ready> & safe");
    assert.equal(await page.locator("#summary-panel ready").count(), 0);
    await page.locator("#history-panel").waitFor();
    assert.equal(await page.locator("#history-panel").textContent(), "Order history loaded");
    assert.deepEqual(await page.evaluate(() => window.treStreamingOrder), {
      shellBeforePanels: true,
      summaryBeforeHistory: true,
    });
    assert.equal(await page.locator("[data-tre-panel-ready]").count(), 0);
    assert.equal(await page.locator("[data-tre-stream-fallback]").count(), 0);
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
  }

  const noJs = await browser.newPage({ javaScriptEnabled: false });
  try {
    const response = await noJs.goto(base);
    assert.equal(response.status(), 200);
    await noJs.getByRole("region", { name: "Order history" }).waitFor();
    await noJs.getByRole("link", { name: "View full page" }).click();
    await noJs.locator("#history-panel").waitFor();
    assert.equal(await noJs.locator("#history-panel").textContent(), "Order history loaded");
    assert.equal(await noJs.locator("#summary-panel").textContent(), "Fast <ready> & safe");
    assert.equal(new URL(noJs.url()).searchParams.get("__tre_render"), "full");
  } finally {
    await noJs.close();
  }

  const unavailableAsset = await browser.newPage();
  try {
    await unavailableAsset.route("**/stream.js", (route) => route.abort());
    await unavailableAsset.goto(base);
    const fallback = unavailableAsset.getByRole("link", { name: "View full page" });
    await fallback.waitFor();
    assert.equal(await unavailableAsset.locator("#history-panel").count(), 0);
    await fallback.click();
    await unavailableAsset.locator("#history-panel").waitFor();
    assert.equal(await unavailableAsset.locator("#history-panel").textContent(), "Order history loaded");
    assert.equal(await unavailableAsset.locator("#summary-panel").textContent(), "Fast <ready> & safe");
  } finally {
    await unavailableAsset.close();
  }
  console.log("Streaming SSR passed in Chromium with JavaScript on, off and the stream asset unavailable");
} finally {
  await browser.close();
}
