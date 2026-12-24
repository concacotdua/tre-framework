import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import { chromium } from "playwright";
import { chromiumTransfer } from "../chromium-metrics.mjs";

const targets = process.argv.slice(2);
assert.equal(targets.length, 2, "Supply Tre and Qwik City base URLs");

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
try {
  for (const javaScriptEnabled of [false, true]) {
    for (const base of targets) {
      const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
      try {
        const page = await context.newPage();
        const transfer = await chromiumTransfer(context, page);
        const scriptErrors = [];
        page.on("pageerror", (error) => scriptErrors.push(error.message));
        page.on("response", (response) => {
          if (response.request().resourceType() === "script" && response.status() >= 400) {
            scriptErrors.push(`Script ${response.status()} ${response.url()}`);
          }
        });
        const start = performance.now();
        const board = await page.goto(base, { waitUntil: "load" });
        assert.equal(board.status(), 200);
        assert.equal(await page.locator("h1").textContent(), "Task Board");
        const boardBody = await board.body();
        assert.match(boardBody.toString(), /Publish release notes/);
        const loaded = performance.now();
        const initialTransfer = await transfer();
        assert.ok(initialTransfer.documentBytes > 0);

        await page.getByRole("link", { name: "Publish release notes" }).click();
        await page.waitForURL("**/tasks/1");
        assert.equal(await page.locator("#task-title").textContent(), "Publish release notes");
        assert.equal(await page.locator("#task-id").textContent(), "1");

        await page.getByRole("link", { name: "Tasks", exact: true }).click();
        await page.waitForURL(new URL("/", base).href);
        await page.locator("#task-title-input").fill("   ");
        await page.getByRole("button", { name: "Add task" }).click();
        await page.getByRole("alert").waitFor();
        assert.match(await page.getByRole("alert").textContent(), /between 1 and 80/);

        const title = "<task> & review";
        const matchingTasks = page.getByRole("link", { name: title, exact: true });
        const priorCount = await matchingTasks.count();
        await page.locator("#task-title-input").fill(title);
        const submitStart = performance.now();
        await page.getByRole("button", { name: "Add task" }).click();
        const createdTask = matchingTasks.nth(priorCount);
        await createdTask.waitFor();
        assert.equal(await matchingTasks.count(), priorCount + 1);
        const submitMs = performance.now() - submitStart;
        await page.reload();
        const detailResponse = page.waitForResponse((response) =>
          response.request().isNavigationRequest() && /\/tasks\/\d+\/?$/.test(new URL(response.url()).pathname)
        );
        await createdTask.click();
        const detail = await detailResponse;
        assert.equal(detail.status(), 200);
        assert.match(await detail.text(), /&lt;task(?:&gt;|>) &amp; review/);
        const newTitle = page.locator("#task-title");
        await newTitle.waitFor();
        assert.equal(await newTitle.textContent(), title);
        assert.equal(await newTitle.locator("task").count(), 0);

        const missing = await page.goto(new URL("/tasks/999999", base).href);
        assert.equal(missing.status(), 404);
        assert.deepEqual(scriptErrors, []);
        console.log(JSON.stringify({
          base,
          javaScriptEnabled,
          boardBrowserLoadMs: loaded - start,
          submitToVisibleRowMs: submitMs,
          decodedBoardBytes: boardBody.length,
          initialTransfer,
          scenarioTransfer: await transfer(),
        }));
      } finally {
        await context.close();
      }
    }
  }
} finally {
  await browser.close();
}
