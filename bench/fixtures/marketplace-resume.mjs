import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";

const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
const { chromium } = require("playwright");
const base = new URL(process.argv[2]);
const primaryRepeats = Number(process.env.TRE_MARKETPLACE_REPEATS ?? 20);
const scalingRepeats = Number(process.env.TRE_MARKETPLACE_SCALING_REPEATS ?? 4);
assert.ok(Number.isSafeInteger(primaryRepeats) && primaryRepeats > 0);
assert.ok(Number.isSafeInteger(scalingRepeats) && scalingRepeats > 0);
const viewport = { width: 390, height: 844 };
const network = { offline: false, latency: 150, downloadThroughput: 200_000, uploadThroughput: 90_000, connectionType: "cellular4g" };
const medium = (value) => +value.toFixed(3);
const marketplace = (cards, mode) => new URL(`/marketplace?cards=${cards}&mode=${mode}`, base).href;
const driver = process.env.GIONG_DRIVER;

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
console.log(JSON.stringify({ type: "config", driver, chromium: browser.version(), viewport, network, cpuSlowdown: 4,
  primaryRepeats, scalingRepeats, quietMs: 250 }));

async function bodyParity(cards) {
  const bodies = await Promise.all(["lazy", "eager", "primary"].map(async (mode) => {
    const response = await fetch(marketplace(cards, mode), { headers: { "accept-encoding": "identity" } });
    assert.equal(response.status, 200);
    return response.text();
  }));
  const [html] = bodies;
  assert.ok(bodies.every((body) => body === html));
  const snapshots = [...html.matchAll(/<script type="tre\/bin"[^>]*>([^<]+)<\/script>/g)];
  assert.equal(snapshots.length, cards);
  return { htmlRawBytes: Buffer.byteLength(html), htmlSha256: createHash("sha256").update(html).digest("hex"),
    snapshotBase64Bytes: snapshots.reduce((total, match) => total + match[1].length, 0) };
}

async function sample(cards, mode, repeat, parity) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: 2, isMobile: true, hasTouch: true, serviceWorkers: "block" });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(15_000);
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const cdp = await context.newCDPSession(page);
    await cdp.send("Network.enable");
    await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
    await cdp.send("Network.emulateNetworkConditions", network);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });
    await cdp.send("Performance.enable");
    const resources = new Map();
    cdp.on("Network.responseReceived", ({ requestId, response, type }) => {
      if (new URL(response.url).origin === base.origin) resources.set(requestId, { type, bytes: 0 });
    });
    cdp.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
      const entry = resources.get(requestId);
      if (entry) entry.bytes = encodedDataLength;
    });
    const bytes = () => {
      const entries = [...resources.values()];
      const sum = (type) => entries.reduce((total, entry) => total + (!type || entry.type === type ? entry.bytes : 0), 0);
      return { wire: sum(), js: sum("Script"), html: sum("Document") };
    };
    const getMetrics = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map(({ name, value }) => [name, value]));
    const baseline = await getMetrics();
    assert.equal((await page.goto(marketplace(cards, mode))).status(), 200);
    const ready = await page.evaluate(() => window.marketplaceReady);
    assert.equal(ready.handlers, { eager: 3, primary: 1, lazy: 0 }[mode]);
    assert.equal(ready.containers, mode === "eager" ? cards : 0);
    await new Promise((resolve) => setTimeout(resolve, 250));
    const initial = bytes();
    const startup = await getMetrics();
    const timing = await page.evaluate(() => ({ fcp: performance.getEntriesByType("paint").find((entry) => entry.name === "first-contentful-paint")?.startTime,
      nodes: document.querySelectorAll("*").length }));
    assert.ok(timing.fcp > 0 && initial.wire > 0 && initial.js > 0 && initial.html > 0);
    assert.ok(startup.TaskDuration >= baseline.TaskDuration && startup.ScriptDuration >= baseline.ScriptDuration);
    const list = page.locator("article.product");
    assert.equal(await list.count(), cards);
    const first = list.first();
    const second = list.nth(1);
    const compare = first.getByRole("button", { name: "Compare" });
    await page.evaluate(() => {
      const result = document.querySelector('[data-result="compare"]');
      window.firstClick = new Promise((resolve) => {
        let clicked;
        document.addEventListener("click", () => { clicked = performance.now(); }, { capture: true, once: true });
        const observer = new MutationObserver(() => {
          if (result.textContent !== "Selected" || clicked === undefined) return;
          observer.disconnect();
          const dom = performance.now() - clicked;
          requestAnimationFrame(() => requestAnimationFrame(() => resolve({ dom, frame: performance.now() - clicked })));
        });
        observer.observe(result, { childList: true, characterData: true, subtree: true });
      });
    });
    await compare.tap();
    const interaction = await page.evaluate(() => Promise.race([
      window.firstClick,
      new Promise((_, reject) => setTimeout(() => reject(new Error("Compare never reached DOM")), 5000)),
    ]));
    const firstAction = bytes();
    assert.equal(await first.locator('[data-result="compare"]').textContent(), "Selected");
    assert.equal(await second.locator('[data-result="compare"]').textContent(), "Not selected");
    assert.deepEqual(await page.evaluate(() => window.marketplaceState()), mode === "eager"
      ? { handlers: 3, containers: cards } : { handlers: 1, containers: 1 });
    assert.ok(mode === "lazy" ? firstAction.wire > initial.wire : firstAction.wire === initial.wire);
    if (cards === 48 && repeat === 1) {
      await first.getByRole("button", { name: "Check pickup" }).tap();
      await first.getByText("Available for pickup").waitFor();
      await first.getByRole("button", { name: "Change size" }).tap();
      await first.getByText("Large", { exact: true }).waitFor();
      await second.getByRole("button", { name: "Compare" }).tap();
      await second.getByText("Selected", { exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(() => window.marketplaceState()), mode === "eager"
        ? { handlers: 3, containers: cards } : { handlers: 3, containers: 2 });
    }
    assert.deepEqual(errors, []);
    return { type: "sample", driver, cards, mode, repeat, ...parity, domNodes: timing.nodes,
      initialContainers: ready.containers, initialHandlers: ready.handlers, fcpMs: medium(timing.fcp),
      readyMs: medium(ready.readyMs), taskMs: medium((startup.TaskDuration - baseline.TaskDuration) * 1000),
      scriptMs: medium((startup.ScriptDuration - baseline.ScriptDuration) * 1000),
      initialWireBytes: initial.wire, initialJsWireBytes: initial.js, htmlWireBytes: initial.html,
      throughFirstClickWireBytes: firstAction.wire, clickToDomMs: medium(interaction.dom), clickToTwoFramesMs: medium(interaction.frame) };
  } finally { await context.close(); }
}

try {
  for (const cards of [48, 12, 192]) {
    const parity = await bodyParity(cards);
    const repeats = cards === 48 ? primaryRepeats : scalingRepeats;
    for (let repeat = 1; repeat <= repeats; repeat++) {
      const modes = cards === 48
        ? [["lazy", "primary", "eager"], ["primary", "eager", "lazy"], ["eager", "lazy", "primary"]][(repeat - 1) % 3]
        : repeat % 2 ? ["lazy", "eager"] : ["eager", "lazy"];
      for (const mode of modes) console.log(JSON.stringify(await sample(cards, mode, repeat, parity)));
    }
  }
  const context = await browser.newContext({ javaScriptEnabled: false });
  try {
    const page = await context.newPage();
    assert.equal((await page.goto(marketplace(48, "lazy"))).status(), 200);
    const first = page.locator("article.product").first();
    await first.getByText("$18.00").waitFor();
    await first.getByRole("link", { name: "Trail daypack 1" }).click();
    await page.getByRole("heading", { name: "Trail daypack 1" }).waitFor();
    console.log(JSON.stringify({ type: "correctness", driver, nativeBrowse: true, isolatedState: true, allActions: true }));
  } finally { await context.close(); }
} finally { await browser.close(); }
