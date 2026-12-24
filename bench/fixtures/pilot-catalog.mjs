import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readdirSync, readFileSync } from "node:fs";
import { chromiumOptions, pilotFetch as fetch } from "./pilot-transport.mjs";
import { soak } from "./pilot-soak.mjs";

const [url, sloPath, suite, pid, durationOverride] = process.argv.slice(2);
const base = new URL(url);
const slo = JSON.parse(readFileSync(sloPath, "utf8"));
const driver = process.env.GIONG_DRIVER;
const round = (value) => +value.toFixed(3);
const percentile = (values, q) => round(values.toSorted((a, b) => a - b)[Math.ceil(values.length * q) - 1]);
const endpoint = (path) => new URL(path, base).href;
const cta = "Start with Gióng Web";
const destination = "/modules/giong-web";
assert.equal(slo.version, 1);

function verify(name, metrics, checks) {
  const pass = Object.values(checks).every(Boolean);
  console.log(JSON.stringify({ type: name, driver, pass, ...metrics, checks }));
  assert.ok(pass, `${name} exceeded its SLO: ${Object.keys(checks).filter((key) => !checks[key]).join(", ")}`);
}

async function browser() {
  const require = createRequire(new URL("./qwik-city/package.json", import.meta.url));
  const { chromium } = require("playwright");
  const instance = await chromium.launch(chromiumOptions());
  try {
    assert.equal((await fetch(endpoint("/modules/missing-module"))).status, 404);
    const native = await instance.newContext({ javaScriptEnabled: false });
    try {
      const page = await native.newPage();
      await page.goto(endpoint("/"));
      await page.keyboard.press("Tab");
      assert.equal(await page.locator(":focus").textContent(), "Skip to content");
      await page.keyboard.press("Tab");
      await page.keyboard.press("Tab");
      assert.equal(await page.locator(":focus").textContent(), cta);
      await page.keyboard.press("Enter");
      await page.waitForURL(endpoint(destination));
      assert.equal(await page.getByRole("heading", { level: 1 }).textContent(), "Gióng Web");
      assert.equal(await page.getByRole("link", { name: "Read integration docs" }).getAttribute("href"),
        "https://github.com/giong-run/Giong/tree/main/giong-web");
      await page.getByText("Deployment notes", { exact: true }).click();
      await page.getByText(/Set request deadlines/).waitFor();
      await page.getByRole("link", { name: "All modules" }).click();
      await page.getByLabel("Search modules").fill("postgresql");
      await page.getByRole("button", { name: "Search" }).click();
      await page.waitForURL(endpoint("/?q=postgresql"));
      assert.equal(await page.locator(".card").count(), 1);
      await page.getByRole("heading", { name: "Gióng PostgreSQL" }).waitFor();
      await page.goto(endpoint("/?q=%3Cimg%20src=x%3E"));
      await page.getByRole("status").getByText("No modules match your search.", { exact: false }).waitFor();
      assert.equal(await page.getByLabel("Search modules").inputValue(), "<img src=x>");
      assert.equal(await page.locator("img").count(), 0);
    } finally { await native.close(); }

    // The detail route has an interactive boundary. Native navigation must work before its scripts arrive.
    const cold = await instance.newContext();
    const scripts = Promise.withResolvers();
    const resume = Promise.withResolvers();
    try {
      const page = await cold.newPage();
      await page.route("**/_tre/**", async (route) => {
        if (route.request().resourceType() !== "script") return route.continue();
        scripts.resolve();
        await resume.promise;
        await route.abort().catch(() => {});
      });
      await page.goto(endpoint(destination), { waitUntil: "commit" });
      await Promise.race([scripts.promise, Bun.sleep(4000).then(() => { throw new Error("Detail scripts were not requested"); })]);
      await page.getByRole("link", { name: "All modules" }).click();
      await page.waitForURL(endpoint("/"), { waitUntil: "commit" });
      await page.getByRole("heading", { name: "Build on Gióng" }).waitFor();
    } finally {
      resume.resolve();
      await cold.close();
    }

    const config = slo.browser;
    const stop = suite === "browser-correctness" ? 1 : config.samplesPerDriver;
    const samples = [];
    for (let sample = 0; sample < stop; sample++) {
      const context = await instance.newContext({ viewport: config.viewport, isMobile: true, hasTouch: true, serviceWorkers: "block" });
      try {
        const page = await context.newPage();
        const cdp = await context.newCDPSession(page);
        const network = config.network;
        await cdp.send("Network.enable");
        await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
        if (suite !== "browser-correctness") {
          await cdp.send("Network.emulateNetworkConditions", { offline: false, latency: network.latencyMs,
            downloadThroughput: network.downloadBytesPerSecond, uploadThroughput: network.uploadBytesPerSecond });
          await cdp.send("Emulation.setCPUThrottlingRate", { rate: config.cpuThrottle });
        }
        const resources = new Map();
        const totals = { bytes: 0, js: 0 };
        cdp.on("Network.responseReceived", ({ requestId, response, type }) => {
          if (new URL(response.url).origin === base.origin) resources.set(requestId, type);
        });
        cdp.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
          if (!resources.has(requestId)) return;
          totals.bytes += encodedDataLength;
          if (resources.get(requestId) === "Script") totals.js += encodedDataLength;
        });
        const paint = (fromClick = false) => page.waitForFunction((fromClick) => {
          const fcp = performance.getEntriesByName("first-contentful-paint")[0];
          if (fcp) return fromClick ? performance.timeOrigin + fcp.startTime - Number(sessionStorage.pilotClick) : fcp.startTime;
        }, fromClick).then((value) => value.jsonValue());
        assert.equal((await page.goto(endpoint("/"))).status(), 200);
        const listingFcpMs = await paint();
        const link = page.getByRole("link", { name: cta });
        await link.evaluate((element) => element.addEventListener("click", () => {
          sessionStorage.pilotClick = String(performance.timeOrigin + performance.now());
        }, { capture: true, once: true }));
        const listing = { ...totals };
        await link.tap();
        await page.waitForURL(endpoint(destination));
        await page.getByRole("heading", { name: "Gióng Web", exact: true }).waitFor();
        const ctaFcpMs = await paint(true);
        assert.ok(ctaFcpMs > 0 && listing.bytes > 0 && totals.bytes > listing.bytes);
        const detail = { bytes: totals.bytes - listing.bytes, js: totals.js - listing.js };
        if (sample === 0) {
          const note = page.getByText("Check readiness, set resource budgets and verify rollback before rollout.");
          assert.equal(await note.isVisible(), false);
          await page.getByRole("button", { name: "Toggle rollout checklist" }).tap();
          await note.waitFor();
        }
        const row = { listingFcpMs: round(listingFcpMs), ctaFcpMs: round(ctaFcpMs), listing, detail };
        samples.push(row);
        console.log(JSON.stringify({ type: "browser-sample", driver, sample: sample + 1, ...row }));
      } finally { await context.close(); }
    }
    const metrics = { chromium: instance.version(), samples: samples.length,
      listingP95FcpMs: percentile(samples.map((x) => x.listingFcpMs), .95),
      ctaP95FcpMs: percentile(samples.map((x) => x.ctaFcpMs), .95),
      maxInitialBytes: Math.max(...samples.flatMap((x) => [x.listing.bytes, x.detail.bytes])),
      maxInitialJsBytes: Math.max(...samples.flatMap((x) => [x.listing.js, x.detail.js])),
      nativeSearch: true, keyboardCta: true, navigationWithScriptsHeld: true, resumedChecklist: true, nativeMissingStatus: 404 };
    verify("browser", metrics, {
      ...(suite === "browser-correctness" ? {} : { listingFcp: metrics.listingP95FcpMs <= config.maxListingP95FcpMs,
        ctaFcp: metrics.ctaP95FcpMs <= config.maxCtaP95DestinationFcpMs }),
      transfer: metrics.maxInitialBytes <= config.maxInitialWireBytes,
      javascript: metrics.maxInitialJsBytes <= config.maxInitialJsWireBytes,
      listingHasNoJs: samples.every((sample) => sample.listing.js === 0),
    });
  } finally { await instance.close(); }
}

function processStats() {
  const proc = `/proc/${pid}`;
  const tasks = readdirSync(`${proc}/task`).sort();
  const nanos = tasks.reduce((sum, id) => sum + Number(readFileSync(`${proc}/task/${id}/schedstat`, "utf8").split(" ")[0]), 0);
  const hwm = Number(readFileSync(`${proc}/status`, "utf8").match(/^VmHWM:\s+(\d+) kB/m)?.[1]);
  const rss = Number(readFileSync(`${proc}/status`, "utf8").match(/^VmRSS:\s+(\d+) kB/m)?.[1]);
  assert.ok(nanos > 0 && hwm > 0);
  return { tasks, nanos, hwm, rss };
}

async function load() {
  const config = slo.server;
  const durationSeconds = durationOverride === undefined ? config.durationSeconds : Number(durationOverride);
  assert.ok(Number.isInteger(durationSeconds) && durationSeconds > 0 && durationSeconds <= (suite === "soak" ? 86400 : 3600));
  const [identity, gzip] = await Promise.all(["identity", "gzip"].map((encoding) => fetch(endpoint("/"), {
    headers: { "accept-encoding": encoding },
  })));
  assert.equal(identity.status, 200);
  assert.equal(gzip.status, 200);
  assert.equal(gzip.headers.get("content-encoding"), "gzip");
  assert.equal(await gzip.text(), await identity.text());
  const workload = [
    ["/", /Build on Gióng/, "list"], ["/", /Explore modules/, "list"],
    ["/?q=postgresql", /Gióng PostgreSQL/, "search"], [destination, /When to use it/, "detail"],
  ];
  async function read(index) {
    const [path, expected] = workload[index % workload.length];
    const response = await fetch(endpoint(path), {
      headers: { "accept-encoding": "gzip" }, signal: AbortSignal.timeout(3000),
    });
    const body = await response.text();
    assert.equal(response.status, 200);
    assert.match(body, expected);
  }
  for (let i = 0; i < 40; i++) await read(i);
  if (suite === "soak") {
    await soak({ config, driver, durationSeconds, pid, read });
    return;
  }
  const attempts = config.arrivalsPerSecond * durationSeconds;
  const before = processStats();
  const started = performance.now() + 25;
  const outcomes = [];
  const lanes = 32;
  const snapshots = [before];
  const progress = durationSeconds > 30 ? setInterval(() => {
    snapshots.push(processStats());
    console.log(JSON.stringify({ type: "load-progress", driver, completed: outcomes.length, attempts,
      failures: outcomes.filter((outcome) => outcome.error !== undefined).length }));
  }, 30_000) : undefined;
  try { await Promise.all(Array.from({ length: lanes }, async (_, lane) => {
    for (let index = lane; index < attempts; index += lanes) {
      const due = started + index * 1000 / config.arrivalsPerSecond;
      let delay = due - performance.now();
      while (delay > 0) {
        await Bun.sleep(Math.ceil(delay));
        delay = due - performance.now();
      }
      let error;
      try { await read(index); } catch (caught) { error = String(caught); }
      outcomes.push({ index, ms: performance.now() - due, error });
    }
  })); } finally { clearInterval(progress); }
  const elapsed = performance.now() - started;
  const after = processStats();
  if (durationSeconds > 30) {
    const perWindow = config.arrivalsPerSecond * 30;
    const windows = Array.from({ length: Math.ceil(attempts / perWindow) }, () => []);
    for (const sample of outcomes) windows[Math.floor(sample.index / perWindow)].push(sample);
    windows.forEach((rows, index) => {
      const start = snapshots[index];
      const end = index + 1 === windows.length ? after : snapshots[index + 1];
      assert.ok(start && end);
      const latencies = rows.map(({ ms }) => ms);
      console.log(JSON.stringify({ type: "load-window", driver, seconds: index * 30, attempts: rows.length,
        failures: rows.filter((row) => row.error !== undefined).length,
        p95Ms: percentile(latencies, .95), p99Ms: percentile(latencies, .99),
        approxCpuUsPerRequest: round((end.nanos - start.nanos) / rows.length / 1000), rssMiB: round(end.rss / 1024) }));
    });
  }
  assert.deepEqual(before.tasks, after.tasks);
  const failures = outcomes.filter(({ error }) => error !== undefined);
  const p95Ms = percentile(outcomes.map(({ ms }) => ms), .95);
  const p99Ms = percentile(outcomes.map(({ ms }) => ms), .99);
  const achievedRate = attempts * 1000 / elapsed;
  const cpuUs = (after.nanos - before.nanos) / attempts / 1000;
  const rssMiB = after.hwm / 1024;
  const byRoute = Object.fromEntries(["list", "search", "detail"].map((route) => {
    const values = outcomes.filter(({ index }) => workload[index % workload.length][2] === route);
    return [route, { attempts: values.length, failures: values.filter((value) => value.error !== undefined).length,
      p95Ms: percentile(values.map(({ ms }) => ms), .95), p99Ms: percentile(values.map(({ ms }) => ms), .99) }];
  }));
  const metrics = { attempts, durationSeconds, failures: failures.length, gzipBodyParity: true, byRoute,
    errorExamples: [...new Set(failures.map(({ error }) => error))].slice(0, 3),
    achievedRate: round(achievedRate), p95Ms, p99Ms, cpuUs: round(cpuUs), rssMiB: round(rssMiB) };
  if (suite === "profile-load") {
    verify("profile-load", metrics, { complete: outcomes.length === attempts, errors: failures.length === 0 });
    return;
  }
  verify("load", metrics, {
    offeredLoad: outcomes.length === attempts && achievedRate >= config.arrivalsPerSecond * config.minAchievedRateFraction,
    errors: failures.length / attempts <= config.maxErrorFraction,
    p95: p95Ms <= config.maxP95Ms,
    p99: p99Ms <= config.maxP99Ms,
    appCpu: cpuUs <= config.maxAppCpuUsPerRequest,
    appRss: rssMiB <= config.maxAppPeakRssMiB,
  });
}

if (suite === "browser" || suite === "browser-correctness") await browser();
else if (["load", "profile-load", "soak"].includes(suite)) await load();
else throw new Error("Expected browser, load, profile-load or soak");
