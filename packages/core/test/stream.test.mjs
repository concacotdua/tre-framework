import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { test } from "bun:test";

const script = readFileSync(new URL("../src/stream.js", import.meta.url), "utf8");

function createDocument(readyState = "loading") {
  const elements = new Map();
  const inserted = [];
  let onMutation;
  let onLoad;
  const document = {
    readyState,
    documentElement: {},
    querySelector(selector) {
      if (selector === "template[data-tre-defer]") {
        return this.querySelectorAll(selector)[0];
      }
      return elements.get(selector);
    },
    querySelectorAll(selector) {
      const prefix = selector.slice(0, -1) + "=";
      return [...elements].filter(([key]) => key.startsWith(prefix)).map(([, element]) => element);
    },
    addEventListener(_event, listener) { onLoad = listener; },
  };
  class MutationObserver {
    constructor(callback) { this.callback = callback; }
    observe() { onMutation = this.callback; }
    disconnect() { onMutation = undefined; }
  }
  function add(selector, attributes = {}) {
    elements.set(selector, {
      ...attributes,
      remove() { elements.delete(selector); },
      replaceWith(content) {
        inserted.push(content);
        this.remove();
      },
    });
  }
  return {
    inserted,
    addPlaceholder(slot) {
      add(`template[data-tre-defer="${slot}"]`);
      add(`[data-tre-fallback="${slot}"]`);
    },
    addPanel(slot, content) { add(`template[data-tre-panel="${slot}"]`, { content }); },
    markReady(slot) { add(`template[data-tre-panel-ready="${slot}"]`, { getAttribute: () => slot }); },
    has(selector) { return elements.has(selector); },
    start() { runInNewContext(script, { document, MutationObserver }); },
    mutate() { onMutation?.(); },
    finish() { onLoad(); },
    observing() { return Boolean(onMutation); },
    add,
  };
}

test("stream panels wait for their closing marker and preserve recovery until the final slot", () => {
  const dom = createDocument();
  dom.start();
  dom.add("[data-tre-stream-fallback]");
  dom.addPlaceholder("1");
  dom.addPlaceholder("2");
  dom.addPanel("2", "summary");
  dom.mutate();
  assert.deepEqual(dom.inserted, []);
  assert.ok(dom.has('[data-tre-fallback="2"]'));

  dom.markReady("2");
  dom.mutate();
  assert.deepEqual(dom.inserted, ["summary"]);
  assert.ok(dom.has("[data-tre-stream-fallback]"));
  assert.ok(!dom.has('[data-tre-fallback="2"]'));
  assert.ok(!dom.has('template[data-tre-panel-ready="2"]'));

  dom.addPanel("1", "history");
  dom.markReady("1");
  dom.finish();
  assert.deepEqual(dom.inserted, ["summary", "history"]);
  assert.ok(!dom.has("[data-tre-stream-fallback]"));
  assert.ok(!dom.observing());
});

test("a late stream script applies already parsed panels", () => {
  const dom = createDocument("complete");
  dom.add("[data-tre-stream-fallback]");
  dom.addPlaceholder("1");
  dom.addPanel("1", "summary");
  dom.markReady("1");
  dom.start();
  assert.deepEqual(dom.inserted, ["summary"]);
  assert.ok(!dom.has("[data-tre-stream-fallback]"));
  assert.ok(!dom.observing());
});

test("incomplete stream panels leave the full document link available", () => {
  const dom = createDocument();
  dom.add("[data-tre-stream-fallback]");
  dom.addPlaceholder("1");
  dom.addPanel("1", "partial");
  dom.markReady("invalid");
  dom.start();
  dom.finish();
  assert.deepEqual(dom.inserted, []);
  assert.ok(dom.has("[data-tre-stream-fallback]"));
  assert.ok(dom.has('[data-tre-fallback="1"]'));
});
