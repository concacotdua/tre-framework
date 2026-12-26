import test from "node:test";
import assert from "node:assert/strict";
import { parseShortcut, matchesShortcut } from "../directives.ts";

test("parseShortcut parses mod+k and shift+alt+p", () => {
  assert.deepEqual(parseShortcut("mod+k"), { mod: true, shift: false, alt: false, key: "k" });
  assert.deepEqual(parseShortcut("Shift+Alt+P"), { mod: false, shift: true, alt: true, key: "p" });
});

test("matchesShortcut matches Cmd+K on macOS and Ctrl+K on Linux/Windows", () => {
  assert.equal(
    matchesShortcut("mod+k", { key: "k", metaKey: true, ctrlKey: false, shiftKey: false, altKey: false }),
    true,
  );
  assert.equal(
    matchesShortcut("mod+k", { key: "K", metaKey: false, ctrlKey: true, shiftKey: false, altKey: false }),
    true,
  );
  assert.equal(
    matchesShortcut("mod+k", { key: "k", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false }),
    false,
  );
});
