import assert from "node:assert/strict";
import { bootResumableKernel, useLexicalScope } from "../packages/core/src/kernel.ts";
import { bytesToBase64url, encodeSnapshot } from "../packages/core/src/snapshot.ts";

const samples = 1000;
const snapshot = bytesToBase64url(encodeSnapshot(new Map([[0, 42]])));
const document = { addEventListener() {}, querySelector() {}, querySelectorAll() { return []; } };

function counter() {
  const container = {
    parentElement: null,
    getAttribute: (name) => name === "tre:container" ? "counter" : null,
    querySelectorAll: (selector) => selector.startsWith("script") ? [state] : [output],
  };
  const state = {
    parentElement: container,
    getAttribute: (name) => name === "tre:c" ? "counter" : null,
    textContent: snapshot,
  };
  const output = { parentElement: container, getAttribute: () => null, textContent: "42" };
  const button = {
    parentElement: container,
    getAttribute: (name) => name === "tre:on" ? "click:inc#0" : null,
  };
  return { button, output };
}

function makeKernel() {
  return bootResumableKernel(document, async () => () => {
    const [count] = useLexicalScope();
    count.value++;
  });
}

function summarize(values) {
  values.sort((left, right) => left - right);
  const at = (quantile) => Number(values[Math.ceil(values.length * quantile) - 1].toFixed(3));
  return { p50Us: at(0.5), p95Us: at(0.95), p99Us: at(0.99) };
}

const cold = [];
const warm = [];
for (let index = -100; index < samples; index++) {
  const kernel = makeKernel();
  const { button, output } = counter();
  const start = performance.now();
  await kernel.dispatchElementEvent("click", button);
  const resumed = performance.now();
  await kernel.dispatchElementEvent("click", button);
  const updated = performance.now();
  assert.equal(output.textContent, "44");
  if (index >= 0) {
    cold.push((resumed - start) * 1000);
    warm.push((updated - resumed) * 1000);
  }
}

const build = await Bun.build({
  entrypoints: [new URL("../packages/core/src/kernel.ts", import.meta.url).pathname],
  minify: true,
  target: "browser",
});
assert.ok(build.success);
const bytes = new Uint8Array(await build.outputs[0].arrayBuffer());
console.log(JSON.stringify({
  runtime: Bun.version,
  platform: process.platform,
  arch: process.arch,
  samples,
  mockedDom: true,
  gzipMinifiedSourceKernelBytes: Bun.gzipSync(bytes).byteLength,
  firstDispatch: summarize(cold),
  subsequentDispatch: summarize(warm),
}, null, 2));
