import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";
import { chromiumTransfer } from "./chromium-metrics.mjs";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const [base] = process.argv.slice(2);
assert.ok(base, "Supply the Gióng-First board URL");

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  for (const javaScriptEnabled of [false, true]) {
    const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      const transfer = await chromiumTransfer(context, page);
      const scriptErrors = [];
      page.on("pageerror", (error) => scriptErrors.push(error.message));
      const posts = [];
      page.on("request", (request) => {
        if (request.method() === "POST") posts.push(request.headers()["x-tre-partial"]);
      });
      const loadStart = performance.now();
      const loaded = await page.goto(base, { waitUntil: "load" });
      const loadMs = performance.now() - loadStart;
      assert.equal(loaded.status(), 200);
      assert.match(await loaded.text(), /Publish release notes/);
      const initialTransfer = await transfer();
      assert.ok(initialTransfer.documentBytes > 0);

      let clickToDomMs = null;
      if (javaScriptEnabled) {
        const clickStart = performance.now();
        await page.getByRole("button", { name: "Local clicks: 0" }).click();
        await page.getByRole("button", { name: "Local clicks: 1" }).waitFor();
        clickToDomMs = performance.now() - clickStart;
      }

      const title = `<task> & review ${randomUUID()}`;
      const task = page.locator("#tasks").getByRole("link", { name: title, exact: true });
      await page.getByLabel("Task title").fill(title);
      const submitStart = performance.now();
      await page.getByRole("button", { name: "Add task" }).click();
      await task.waitFor();
      const submitToVisibleRowMs = performance.now() - submitStart;
      assert.deepEqual(posts, [javaScriptEnabled ? "1" : undefined]);
      const reloaded = await page.reload();
      assert.equal(reloaded.status(), 200);
      assert.match(await reloaded.text(), /&lt;task&gt; &amp; review/);
      assert.equal(await task.textContent(), title);
      assert.equal(await page.locator("#tasks task").count(), 0);
      if (javaScriptEnabled) {
        const href = await task.getAttribute("href");
        await page.evaluate(() => { window.treProbeState = "same document"; });
        const detailUrl = new URL(href, base).href;
        await Promise.all([
          page.waitForRequest((request) => request.url() === detailUrl && request.headers()["x-tre-partial"] === "1"),
          task.click(),
        ]);
        await page.getByRole("heading", { name: title, exact: true }).waitFor();
        assert.equal(page.url(), detailUrl);
        assert.equal(await page.evaluate(() => window.treProbeState), "same document");
        assert.equal(await page.evaluate(() => document.activeElement?.tagName), "MAIN");

        let rejectedPartial = 0;
        await page.route(base, (route) => {
          if (route.request().headers()["x-tre-partial"] !== "1") return route.continue();
          rejectedPartial++;
          return route.fulfill({
            contentType: "text/html",
            body: '<!doctype html><meta name="tre-release" content="other"><div tre:container="root">Stale patch</div>',
          });
        });
        await Promise.all([
          page.waitForRequest((request) => request.url() === base && request.isNavigationRequest()),
          page.getByRole("link", { name: "Back to tasks" }).click(),
        ]);
        await task.waitFor();
        await page.waitForLoadState("load");
        assert.equal(rejectedPartial, 1);
        assert.equal(await page.evaluate(() => window.treProbeState), undefined);
        await page.unroute(base);

        const latest = page.locator("#tasks").getByRole("link", { name: "Publish release notes", exact: true });
        const latestUrl = new URL(await latest.getAttribute("href"), base).href;
        const isFirstPartial = (request) => request.url() === detailUrl && request.headers()["x-tre-partial"] === "1";
        await page.evaluate(() => { window.treProbeState = "same document"; });
        const releaseFirst = Promise.withResolvers();
        const holdFirst = async (route) => {
          await releaseFirst.promise;
          await route.continue().catch(() => {}); // Chromium may already have canceled the request.
        };
        await page.route(detailUrl, holdFirst);
        try {
          await Promise.all([page.waitForRequest(isFirstPartial), task.click()]);
          const [canceled] = await Promise.all([
            page.waitForEvent("requestfailed", { predicate: isFirstPartial }),
            (async () => {
              await latest.click();
              await page.getByRole("heading", { name: "Publish release notes", exact: true }).waitFor();
              releaseFirst.resolve();
            })(),
          ]);
          assert.match(canceled.failure().errorText, /ERR_ABORTED/);
          assert.equal(page.url(), latestUrl);
          assert.equal(await page.evaluate(() => window.treProbeState), "same document");
        } finally {
          releaseFirst.resolve();
          await page.unroute(detailUrl, holdFirst);
        }
        await page.getByRole("link", { name: "Back to tasks" }).click();
        await task.waitFor();
        console.log("Overlapping navigation canceled the first GET and rendered the latest route");

        let failedPosts = 0;
        await page.route(base, (route) => {
          if (route.request().method() !== "POST") return route.continue();
          failedPosts++;
          return route.abort("failed");
        });
        const draft = "Keep this draft if the connection drops";
        await page.getByLabel("Task title").fill(draft);
        await page.getByRole("button", { name: "Add task" }).click();
        const notice = page.locator("form [data-tre-form-notice]");
        await notice.waitFor();
        assert.match(await notice.textContent(), /could not confirm/);
        assert.equal(await page.getByLabel("Task title").inputValue(), draft);
        assert.equal(failedPosts, 1);
        await page.unroute(base);

        let missingEnhancer = 0;
        await page.route("**/enhance.js", (route) => {
          missingEnhancer++;
          return route.abort("failed");
        });
        await page.reload();
        await Promise.all([
          page.waitForRequest((request) => request.url() === detailUrl && request.isNavigationRequest()),
          task.click(),
        ]);
        await page.getByRole("heading", { name: title, exact: true }).waitFor();
        assert.ok(missingEnhancer >= 1);
      }
      assert.deepEqual(scriptErrors, []);
      console.log(JSON.stringify({ javaScriptEnabled, loadMs, initialTransfer, clickToDomMs, submitToVisibleRowMs }));
    } finally {
      await context.close();
    }
  }
} finally {
  await browser.close();
}
