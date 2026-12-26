import test from "node:test";
import assert from "node:assert/strict";
import { defineIcons } from "../index.ts";

test("renderIcon outputs accessible inline SVG and supports sprite mode", () => {
  const icons = defineIcons();
  const inline = icons.renderIcon("search", { size: 16, label: "Search notes" });
  assert.match(inline, /width="16"/);
  assert.match(inline, /role="img" aria-label="Search notes"/);
  assert.match(inline, /<circle cx="11"/);

  const spriteRef = icons.renderIcon("bolt", { sprite: true });
  assert.match(spriteRef, /<use href="#tre-icon-bolt"\/>/);
});

test("renderSprite deduplicates used icons into one hidden SVG", () => {
  const icons = defineIcons({
    bamboo: { body: '<path d="M12 2v20"/>' },
  });
  const sprite = icons.renderSprite(["search", "search", "bamboo"]);
  assert.equal((sprite.match(/id="tre-icon-search"/g) ?? []).length, 1);
  assert.match(sprite, /id="tre-icon-bamboo"/);
});
