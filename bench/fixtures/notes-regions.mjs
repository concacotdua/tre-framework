import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const base = new URL(process.argv[2]);
const patchType = "application/vnd.tre.region+html";
const selector = (region, id) => `[data-tre-region="${region}"][data-tre-key="${id}"]`;
const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });

try {
  for (const javaScriptEnabled of [false, true]) {
    const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
    try {
      const page = await context.newPage();
      page.setDefaultTimeout(10_000);
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));

      for (const [path, region] of [["/notes", "note-row"], ["/notes/1", "note-detail"]]) {
        assert.equal((await page.goto(new URL(path, base).href)).status(), 200);
        const target = page.locator(selector(region, 1));
        const revision = BigInt(await target.getAttribute("data-tre-revision"));
        const title = `<note> & ${randomUUID()}`;
        const requests = [];
        const record = (request) => {
          if (new URL(request.url()).pathname === path) requests.push(request.method());
        };
        if (javaScriptEnabled) await page.locator("main").evaluate((main) => main.dataset.preserved = "yes");

        await target.getByLabel("Title").fill(title);
        page.on("request", record);
        const submitted = page.waitForResponse((response) => response.request().method() === "POST");
        await target.getByRole("button", { name: "Save title" }).click();
        const response = await submitted;
        assert.equal(response.status(), javaScriptEnabled ? 200 : 303);
        await target.getByRole("heading", { name: title, exact: true }).waitFor();
        page.off("request", record);
        assert.equal(BigInt(await target.getAttribute("data-tre-revision")), revision + 1n);
        assert.deepEqual(requests, javaScriptEnabled ? ["POST"] : ["POST", "GET"]);

        let patchBytes = null;
        if (javaScriptEnabled) {
          assert.ok(response.headers()["content-type"].startsWith(patchType));
          assert.equal(await page.locator("main").getAttribute("data-preserved"), "yes");
          const html = await response.text();
          assert.match(html, /&lt;note&gt; &amp;/);
          assert.doesNotMatch(html, /<!doctype|<main/i);
          patchBytes = Buffer.byteLength(html);
        }
        assert.equal((await page.reload()).status(), 200);
        await target.getByRole("heading", { name: title, exact: true }).waitFor();
        console.log(JSON.stringify({ path, javaScriptEnabled, requests, patchBytes }));
      }

      const detailUrl = new URL("/notes/1", base).href;
      await page.goto(detailUrl);
      const detail = page.locator(selector("note-detail", 1));
      await detail.getByLabel("Title").fill("   ");
      const rejected = page.waitForResponse((response) => response.request().method() === "POST");
      await detail.getByRole("button", { name: "Save title" }).click();
      assert.equal((await rejected).status(), 422);
      const validationNotice = page.getByRole("alert");
      await validationNotice.waitFor();
      assert.equal(await validationNotice.textContent(), "Enter a title between 1 and 80 characters.");
      if (javaScriptEnabled) assert.equal(await detail.getByLabel("Title").inputValue(), "   ");
      assert.deepEqual(errors, []);

      const latest = await context.request.get(detailUrl);
      const revision = (await latest.text()).match(/data-tre-revision="(\d+)"/)[1];
      const conflictTitle = `Conflict ${randomUUID()}`;
      const post = (title) => context.request.post(detailUrl, {
        headers: { Origin: base.origin, "x-tre-partial": "1" },
        form: { id: "1", revision, title },
      });
      const [left, right] = await Promise.all([post(conflictTitle), post(conflictTitle + " later")]);
      assert.deepEqual([left.status(), right.status()].sort(), [200, 409]);
      const winner = left.status() === 200 ? conflictTitle : conflictTitle + " later";
      await page.goto(detailUrl);
      await detail.getByRole("heading", { name: winner, exact: true }).waitFor();

      if (javaScriptEnabled) {
        const currentRevision = await detail.getAttribute("data-tre-revision");
        let requests = 0;
        await page.route(detailUrl, async (route) => {
          requests++;
          await route.fulfill({
            status: 200,
            contentType: patchType,
            body: `<div data-tre-region="note-detail" data-tre-key="1" data-tre-revision="${revision}"><h1>Stale result</h1></div>`,
          });
        });
        await detail.getByRole("button", { name: "Save title" }).click();
        await page.waitForFunction((region) => !document.querySelector(`${region} form`)?.hasAttribute("aria-busy"), selector("note-detail", 1));
        assert.equal(requests, 1);
        assert.equal(await detail.getAttribute("data-tre-revision"), currentRevision);
        await detail.getByRole("heading", { name: winner, exact: true }).waitFor();
        await page.unroute(detailUrl);

        let saves = 0;
        const committed = `Committed ${randomUUID()}`;
        await page.route(detailUrl, async (route) => {
          saves++;
          assert.equal((await route.fetch()).status(), 200);
          await route.abort("failed");
        });
        await detail.getByLabel("Title").fill(committed);
        await detail.getByRole("button", { name: "Save title" }).click();
        const unconfirmed = page.getByRole("alert");
        await unconfirmed.waitFor();
        assert.match(await unconfirmed.textContent(), /could not confirm/);
        assert.equal(await detail.getByLabel("Title").inputValue(), committed);
        await page.unroute(detailUrl);
        await page.reload();
        await detail.getByRole("heading", { name: committed, exact: true }).waitFor();
        assert.equal(BigInt(await detail.getAttribute("data-tre-revision")), BigInt(currentRevision) + 1n);
        assert.equal(saves, 1);
        assert.deepEqual(errors, []);
      }
      console.log(JSON.stringify({ javaScriptEnabled, validation: 422, simultaneousUpdate: [200, 409] }));
    } finally {
      await context.close();
    }
  }
} finally {
  await browser.close();
}
