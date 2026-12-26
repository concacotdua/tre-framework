import assert from "node:assert/strict";
import { chromium, firefox, webkit } from "playwright";

const [origin, label] = process.argv.slice(2);
assert.ok(origin && label, "usage: node test/browser.mjs <origin> <label>");
const { TRE_TEST_EMAIL: email, TRE_TEST_PASSWORD: password,
  TRE_TEST_SECOND_EMAIL: secondEmail, TRE_TEST_SECOND_PASSWORD: secondPassword } = process.env;
assert.ok(email && password && secondEmail && secondPassword, "Set both test-account emails and passwords");
const url = (path) => new URL(path, origin).href;
const cookie = async (context) => (await context.cookies()).find(({ name }) =>
  name === "tre_local_session" || name === "__Host-tre_session");
const postResponse = (page, path) => page.waitForResponse((res) =>
  new URL(res.url()).pathname === path && res.request().method() === "POST");

async function signIn(page, email, password, status) {
  await page.getByLabel("Email", { exact: true }).fill(email);
  await page.getByLabel("Password", { exact: true }).fill(password);
  const pending = postResponse(page, "/login");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  const response = await pending;
  assert.equal(response.status(), status, await response.text().catch(() => ""));
  assert.equal(response.request().headers()["x-tre-partial"], undefined);
}

const engines = { chromium, firefox, webkit };
const selected = process.env.TRE_TEST_BROWSER ? [process.env.TRE_TEST_BROWSER] : Object.keys(engines);
for (const name of selected) {
  const browser = await engines[name].launch();
  try {
    for (const javaScriptEnabled of [false, true]) {
      const context = await browser.newContext({ javaScriptEnabled });
      const page = await context.newPage();
      page.setDefaultTimeout(8000);
      const title = `${label} ${name} ${javaScriptEnabled ? "enhanced" : "native"} <&>`;
      const body = "Check that the note body persists <&>";
      try {
        const first = await page.goto(url("/notes"));
        assert.equal(first.status(), 200);
        assert.equal(new URL(page.url()).pathname, "/login");
        assert.equal(first.headers()["cache-control"], "private, no-store");
        const preauth = await cookie(context);
        assert.ok(preauth?.httpOnly);
        assert.equal(preauth.sameSite, "Lax");

        await signIn(page, email, "not-the-test-password", 401);
        await page.getByRole("alert").getByText("Email or password is incorrect.").waitFor();
        assert.equal(await page.getByLabel("Password").inputValue(), "");
        await signIn(page, email, password, 303);
        await page.waitForURL(url("/notes"));
        const authenticated = await cookie(context);
        assert.ok(authenticated?.value && authenticated.value !== preauth.value);
        assert.equal(await page.locator("svg[data-tre-icon-sprite]").count(), 1);
        assert.equal(await page.locator("symbol#tre-icon-chevron-right").count(), 1);
        assert.equal(await page.locator("symbol#tre-icon-trash").count(), 0);
        const arrow = page.locator('tbody use[href="#tre-icon-chevron-right"]').first();
        const arrowBox = await arrow.boundingBox();
        assert.ok(arrowBox?.width > 0 && arrowBox.height > 0);
        const grove = page.locator(".dots-grove");
        const motion = () => grove.evaluate((element) => ({
          supported: CSS.supports("animation-timeline: view()"),
          animation: getComputedStyle(element).animationName,
        }));
        await page.emulateMedia({ reducedMotion: "no-preference" });
        const normal = await motion();
        assert.equal(normal.animation, normal.supported ? "tre-parallax" : "none");
        await page.emulateMedia({ reducedMotion: "reduce" });
        assert.equal((await motion()).animation, "none");
        assert.equal((await page.request.get(url("/logout"), { maxRedirects: 0 })).status(), 405);
        assert.equal((await page.request.post(url("/notes"), {
          headers: { origin }, form: { title: "Missing form token" },
        })).status(), 403);

        await page.getByRole("checkbox", { name: "ideas", exact: true }).check();
        await page.getByRole("checkbox", { name: "work", exact: true }).check();
        await page.getByRole("button", { name: "Apply", exact: true }).click();
        await page.waitForURL((value) => value.searchParams.getAll("tag").join(",") === "ideas,work");
        const table = page.getByRole("table", { name: "Notes", exact: true });
        await table.getByRole("link").first().waitFor();
        assert.equal(await table.getByRole("link").count(), 10);
        assert.equal(await table.getByText("QA ideas only", { exact: true }).count(), 0);
        assert.equal(await table.getByText("QA work only", { exact: true }).count(), 0);
        assert.equal(await table.getByText("QA other account", { exact: true }).count(), 0);

        await page.getByRole("link", { name: "Next", exact: true }).click();
        await page.waitForURL((value) => value.searchParams.get("page") === "2");
        await page.getByText("Page 2", { exact: true }).waitFor();
        assert.equal(new URL(page.url()).searchParams.getAll("tag").join(","), "ideas,work");
        assert.equal(await page.getByRole("checkbox", { name: "ideas", exact: true }).isChecked(), true);
        assert.equal(await page.getByRole("checkbox", { name: "work", exact: true }).isChecked(), true);
        assert.equal(await table.getByRole("link").count(), 2);
        await page.getByRole("link", { name: "Previous", exact: true }).click();
        await page.getByText("Page 1", { exact: true }).waitFor();

        const create = page.getByRole("form", { name: "New note", exact: true });
        await create.getByLabel("Title", { exact: true }).fill("   ");
        await create.getByLabel("Note (optional)", { exact: true }).fill(body);
        let submitted = postResponse(page, "/notes");
        await create.getByRole("button", { name: "Save note" }).click();
        assert.equal((await submitted).status(), 422);
        await create.getByRole("alert").getByText("Enter a title with 1–80 characters.").waitFor();
        assert.equal(await create.getByLabel("Title", { exact: true }).getAttribute("aria-invalid"), "true");
        assert.equal(await create.getByLabel("Note (optional)").inputValue(), body);
        await create.getByLabel("Title", { exact: true }).fill(title);
        await create.getByLabel("Tags (optional)").fill("ideas, work");
        submitted = postResponse(page, "/notes");
        await create.getByRole("button", { name: "Save note" }).click();
        const created = await submitted;
        assert.equal(created.status(), 303);
        assert.equal(created.request().headers()["x-tre-partial"], javaScriptEnabled ? "1" : undefined);

        const note = table.getByRole("link", { name: title, exact: true });
        await note.waitFor();
        const href = await note.getAttribute("href");
        assert.match(href, /^\/notes\/\d+$/);
        await note.click();
        await page.getByRole("heading", { name: title, exact: true }).waitFor();
        assert.equal(await page.locator("svg[data-tre-icon-sprite]").count(), 1);
        assert.equal(await page.locator("symbol#tre-icon-trash").count(), 1);
        assert.equal(await page.locator("symbol#tre-icon-search").count(), 0);
        await page.reload();
        assert.equal(await page.locator(".dots-note-body").textContent(), body);
        assert.equal((await page.request.get(url("/notes/0"))).status(), 404);
        const edit = page.getByRole("form", { name: "Edit note", exact: true });
        assert.equal(await edit.getByLabel("Title", { exact: true }).inputValue(), title);
        assert.equal(await edit.getByLabel("Note", { exact: true }).inputValue(), body);
        assert.equal(await edit.getByLabel("Tags", { exact: true }).inputValue(), "ideas, work");

        const other = await browser.newContext({ javaScriptEnabled });
        try {
          const otherPage = await other.newPage();
          await otherPage.goto(url("/login"));
          await signIn(otherPage, secondEmail, secondPassword, 303);
          await otherPage.waitForURL(url("/notes"));
          assert.equal((await otherPage.request.get(url(href))).status(), 404);
        } finally {
          await other.close();
        }

        await edit.getByLabel("Note", { exact: true }).fill("Draft retained after an invalid edit");
        await edit.getByLabel("Tags", { exact: true }).fill("two words");
        submitted = postResponse(page, href);
        await edit.getByRole("button", { name: "Save changes" }).click();
        assert.equal((await submitted).status(), 422);
        await edit.getByText("Use up to six tags with letters a–z, digits or hyphens.").waitFor();
        assert.equal(await edit.getByLabel("Note", { exact: true }).inputValue(), "Draft retained after an invalid edit");
        await edit.getByLabel("Title", { exact: true }).fill(`${title} edited`);
        await edit.getByLabel("Tags", { exact: true }).fill("ideas, work");
        submitted = postResponse(page, href);
        await edit.getByRole("button", { name: "Save changes" }).click();
        assert.equal((await submitted).status(), 303);
        await page.getByRole("heading", { name: `${title} edited`, exact: true }).waitFor();
        await page.reload();
        assert.equal(await page.locator(".dots-note-body").textContent(), "Draft retained after an invalid edit");

        submitted = postResponse(page, href);
        await page.getByRole("button", { name: "Delete note", exact: true }).click();
        assert.equal((await submitted).status(), 303);
        await page.waitForURL(url("/notes"));
        assert.equal((await page.request.get(url(href))).status(), 404);

        submitted = postResponse(page, "/logout");
        await page.getByRole("button", { name: "Sign out", exact: true }).click();
        const logout = await submitted;
        assert.equal(logout.status(), 303);
        assert.equal(logout.request().headers()["x-tre-partial"], undefined);
        await page.waitForURL(url("/login"));
        assert.notEqual((await cookie(context))?.value, authenticated.value);
        assert.equal((await page.request.get(url("/notes"), { maxRedirects: 0 })).status(), 303);
        console.log(`PASS ${name} JS ${javaScriptEnabled ? "on" : "off"}: auth, two tags, pagination, CRUD, 422 drafts, isolation, logout, SVG sprite, reduced motion`);
      } catch (error) {
        console.error(`FAIL ${name} JS ${javaScriptEnabled ? "on" : "off"} at ${page.url()}: ${error.message}`);
        throw error;
      } finally {
        await context.close();
      }
    }
  } finally {
    await browser.close();
  }
}
