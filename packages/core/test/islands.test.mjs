import test from "node:test";
import assert from "node:assert/strict";
import { bootIslands, mountIsland, parseIslandProps } from "../src/islands.ts";

function fakeElement(attrs) {
  const map = new Map(Object.entries(attrs));
  return {
    getAttribute: (k) => map.get(k) ?? null,
    setAttribute: (k, v) => map.set(k, v),
  };
}

test("parseIslandProps handles valid JSON, empty, and malformed strings safely", () => {
  assert.deepEqual(parseIslandProps('{"rows":10000}'), { rows: 10000 });
  assert.deepEqual(parseIslandProps(null), {});
  assert.deepEqual(parseIslandProps("{bad json"), {});
});

test("bootIslands mounts load & spa immediately and defers idle islands", async () => {
  const mounted = [];
  const importer = async (spec) => ({
    mount: (_el, props) => {
      mounted.push({ spec, props });
    },
  });

  const elLoad = fakeElement({
    "data-tre-mode": "load",
    "data-tre-module": "/_tre/islands/chart.js",
    "data-tre-props": '{"points":500}',
  });
  const elSpa = fakeElement({
    "data-tre-mode": "spa",
    "data-tre-module": "/_tre/islands/studio-spa.js",
    "data-tre-props": '{"project":"demo"}',
  });
  const elIdle = fakeElement({
    "data-tre-mode": "idle",
    "data-tre-module": "/_tre/islands/analytics.js",
  });

  const { immediate, deferredCount } = bootIslands([elLoad, elSpa, elIdle], importer);
  assert.equal(immediate.length, 2);
  assert.equal(deferredCount, 1);

  await Promise.all(immediate);
  assert.equal(mounted.length, 2);
  assert.equal(mounted[0].spec, "/_tre/islands/chart.js");
  assert.deepEqual(mounted[0].props, { points: 500 });
  assert.equal(mounted[1].spec, "/_tre/islands/studio-spa.js");

  // Idempotent: second mountIsland call is a no-op
  const second = await mountIsland(elLoad, importer);
  assert.equal(second, false);
});

test("an incomplete island can retry without running duplicate mounts", async () => {
  const host = fakeElement({ "data-tre-module": "/counter.js" });
  await assert.rejects(mountIsland(host, async () => ({})), /must export mount/);
  assert.equal(host.getAttribute("data-tre-mounted"), null);

  let mounted = 0;
  const load = async () => ({ mount: () => { mounted++; } });
  const first = mountIsland(host, load);
  assert.equal(await mountIsland(host, load), false);
  assert.equal(await first, true);
  assert.equal(mounted, 1);
  assert.equal(host.getAttribute("data-tre-mounted"), "1");
});
