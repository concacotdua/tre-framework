import assert from "node:assert/strict";
import { chromium } from "playwright";

const [origin, label] = process.argv.slice(2);
assert.ok(origin && label, "usage: bun test/browser.mjs <origin> <label>");
const notesUrl = new URL("/notes", origin).href;
const browser = await chromium.launch({ args: ["--no-sandbox", "--disable-dev-shm-usage"] });

try {
  for (const javaScriptEnabled of [false, true]) {
    const page = await browser.newPage({ javaScriptEnabled });
    const title = `${label} ${javaScriptEnabled ? "enhanced" : "native"} <&>`;
    const body = "Check that the note body persists <&>";
    try {
      const response = await page.goto(notesUrl);
      assert.equal(response.status(), 200);
      await page.locator("#app-layout #notes-layout h1").filter({ hasText: /^Tre Dots$/ }).waitFor();
      assert.equal(await page.getByLabel("Sort notes").inputValue(), "newest");

      await page.getByLabel("Title", { exact: true }).fill("   ");
      await page.getByLabel("Note (optional)", { exact: true }).fill(body);
      const invalid = page.waitForResponse((res) => res.url() === notesUrl && res.request().method() === "POST");
      await page.getByRole("button", { name: "Save note" }).click();
      assert.equal((await invalid).status(), 422);
      await page.getByRole("alert").getByText("Enter a title with 1–80 characters.").waitFor();
      assert.equal(await page.getByLabel("Title", { exact: true }).getAttribute("aria-invalid"), "true");
      assert.equal(await page.getByLabel("Note (optional)", { exact: true }).inputValue(), body);

      await page.getByLabel("Title", { exact: true }).fill(title);
      await page.getByLabel("Note (optional)", { exact: true }).fill(body);
      const submitted = page.waitForResponse((res) => res.url() === notesUrl && res.request().method() === "POST" && res.status() === 303);
      await page.getByRole("button", { name: "Save note" }).click();
      const post = (await submitted).request();
      assert.equal(post.headers()["x-tre-partial"], javaScriptEnabled ? "1" : undefined);

      const table = page.getByRole("table", { name: "Notes", exact: true });
      await table.getByRole("link", { name: title, exact: true }).waitFor();
      await page.getByLabel("Search titles").fill(title);
      await page.getByLabel("Sort notes").selectOption("oldest");
      await page.getByRole("button", { name: "Apply", exact: true }).click();
      await page.waitForURL((url) => url.searchParams.get("q") === title && url.searchParams.get("sort") === "oldest");
      assert.equal(await page.getByLabel("Sort notes").inputValue(), "oldest");
      const note = table.getByRole("link", { name: title, exact: true });
      const href = await note.getAttribute("href");
      assert.match(href, /^\/notes\/\d+$/);
      assert.equal(await note.count(), 1);
      await note.click();
      await page.getByRole("heading", { name: title, exact: true }).waitFor();
      assert.equal(new URL(page.url()).pathname, href);
      await page.locator("#app-layout #notes-layout h1").waitFor();
      await page.reload();
      await page.getByRole("heading", { name: title, exact: true }).waitFor();
      await page.getByText(body, { exact: true }).waitFor();
      assert.equal((await page.request.get(new URL("/notes/0", origin).href)).status(), 404);
      console.log(`${label}: ${javaScriptEnabled ? "enhanced" : "native"} form, draft recovery, server filter and persisted detail passed`);
    } finally {
      await page.close();
    }
  }
} finally {
  await browser.close();
}
