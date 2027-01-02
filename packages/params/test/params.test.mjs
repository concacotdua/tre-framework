import test from "node:test";
import assert from "node:assert/strict";
import { defineParams, string, int, bool, oneOf, list } from "../index.ts";

const notesParams = defineParams({
  q: string("", { maxLength: 20 }),
  page: int(1, { min: 1, max: 100 }),
  archived: bool(false),
  sort: oneOf(["newest", "oldest", "title"], "newest"),
  tag: list({ maxItems: 3 }),
});

test("parse applies defaults, clamps ints, and ignores invalid enums", () => {
  const parsed = notesParams.parse("?q=%20Launch%20&page=999&archived=1&sort=invalid&tag=rust&tag=rust&tag=ssr");
  assert.deepEqual(parsed, {
    q: "Launch",
    page: 100,
    archived: true,
    sort: "newest",
    tag: ["rust", "ssr"],
  });
});

test("href omits default values and produces clean URLs", () => {
  const current = notesParams.parse("?q=tre&page=2&sort=oldest");
  assert.equal(notesParams.href("/notes", current, { page: 1 }), "/notes?q=tre&sort=oldest");
  assert.equal(notesParams.href("/notes", current, { q: "", page: 1, sort: "newest" }), "/notes");
});

test("hiddenFields preserves active params while omitting overridden form fields", () => {
  const current = notesParams.parse("?q=tre&page=3&sort=title&tag=rust&tag=io");
  assert.deepEqual(notesParams.hiddenFields(current, ["q", "page"]), [
    { name: "sort", value: "title" },
    { name: "tag", value: "rust" },
    { name: "tag", value: "io" },
  ]);
});

test("SSR tuples keep repeat order and produce a canonical query", () => {
  const values = notesParams.parse([["q", " Tre Đốt "], ["tag", "rust"], ["tag", "live"],
    ["tag", "rust"], ["page", "2"], ["q", "ignored"]]);
  assert.equal(values.q, "Tre Đốt");
  assert.deepEqual(values.tag, ["rust", "live"]);
  const href = notesParams.href("/notes", values, { page: 999 });
  assert.equal(href, "/notes?q=Tre+%C4%90%E1%BB%91t&page=100&tag=rust&tag=live");
  assert.deepEqual(notesParams.parse(href), { ...values, page: 100 });
});
