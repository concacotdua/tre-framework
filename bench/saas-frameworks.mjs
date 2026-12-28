import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { readdir, stat } from "node:fs/promises";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { gzipSync } from "node:zlib";
import { chromiumTransfer } from "./fixtures/chromium-metrics.mjs";
import { runOpenLoop } from "./open-loop.mjs";

const [tre, qwik, trePid, qwikPid, scratch, output, mode] = process.argv.slice(2);
assert.ok(tre && qwik && trePid && qwikPid && scratch && output, "Run this through bench/saas-frameworks.sh");
const smoke = mode === "--smoke";
const require = createRequire(join(scratch, "qwik/package.json"));
const playwright = require("playwright");
const targets = { tre: { url: tre, pid: trePid }, qwik: { url: qwik, pid: qwikPid } };
const dedicatedLoadCpu = process.env.TRE_SAAS_LOAD_CPU;
const clockTicks = process.platform === "linux"
  ? Number(spawnSync("getconf", ["CLK_TCK"], { encoding: "utf8" }).stdout)
  : null;
assert.ok(clockTicks === null || Number.isInteger(clockTicks) && clockTicks > 0, "Cannot read Linux clock ticks");
const cases = [
  { name: "dashboard", path: "/" },
  { name: "filter-page-2", path: "/?q=bench-app&status=active&sort=name&page=2" },
];

function integer(name, fallback, max) {
  const value = Number(process.env[name] ?? fallback);
  assert.ok(Number.isSafeInteger(value) && value > 0 && value <= max, `${name} must be an integer from 1 to ${max}`);
  return value;
}

const runs = integer("TRE_SAAS_RUNS", smoke ? 1 : 3, 20);
const seconds = integer("TRE_SAAS_SECONDS", smoke ? 1 : 10, 120);
const browserRuns = integer("TRE_SAAS_BROWSER_RUNS", smoke ? 1 : 5, 25);
const pairOrder = process.env.TRE_SAAS_PAIR_ORDER ?? "alternate";
assert.ok(["ab", "alternate"].includes(pairOrder), "TRE_SAAS_PAIR_ORDER must be ab or alternate");
const rates = (process.env.TRE_SAAS_RATES ?? (smoke ? "20" : "50,150,300"))
  .split(",").map(Number);
assert.ok(rates.length && rates.every(rate => Number.isSafeInteger(rate) && rate >= 1 && rate <= 2000),
  "TRE_SAAS_RATES must contain comma-separated integers from 1 to 2000");

function append(file, item) {
  appendFileSync(join(output, file), JSON.stringify(item) + "\n");
}

function targetOrder(run) {
  return pairOrder === "ab" || run % 2 === 0 ? ["tre", "qwik"] : ["qwik", "tre"];
}

async function pageFor(browser, options = {}) {
  const context = await browser.newContext({ reducedMotion: "reduce", ...options });
  // Live delivery is a separate benchmark. Retain the framework's scripts
  // but keep the streaming request out of browser timings.
  await context.route("**/_tre/live-region?*", route => route.abort());
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  return { context, page };
}

async function dashboard(page, url) {
  assert.equal((await page.goto(url)).status(), 200);
  await page.getByRole("heading", { name: "Projects", exact: true }).waitFor();
  await page.getByRole("table", { name: "Workspace Projects" }).waitFor();
}

async function snapshot(page) {
  const rows = await page.locator("tbody tr").evaluateAll(elements =>
    elements.map(tr => Array.from(tr.cells, cell => cell.textContent.trim())));
  const activity = (await page.locator(".saas-feed li").allTextContents()).map(item => item.trim());
  return { rows, activity };
}

async function parity(browser, browserName, javaScriptEnabled) {
  const results = {};
  for (const [label, { url }] of Object.entries(targets)) {
    const { context, page } = await pageFor(browser, { javaScriptEnabled });
    try {
      await dashboard(page, url + "/");
      const initial = await snapshot(page);
      assert.equal(initial.rows.length, 20);
      assert.equal(initial.activity.length, 8);

      await dashboard(page, url + "/?status=active&sort=name");
      await page.getByRole("searchbox").fill("bench-app");
      await page.getByRole("button", { name: "Filter" }).click();
      await page.waitForURL(current => current.searchParams.get("q") === "bench-app");
      const filtered = await snapshot(page);
      assert.equal(filtered.rows.length, 20);
      assert.ok(filtered.rows.every(row => row[0].startsWith("bench-app-") && row[1] === "active"));
      await page.getByRole("link", { name: "Next page" }).click();
      await page.waitForURL(current => current.searchParams.get("page") === "2");
      const query = new URL(page.url()).searchParams;
      assert.equal(query.get("q"), "bench-app");
      assert.equal(query.get("status"), "active");
      assert.equal(query.get("sort"), "name");
      const second = await snapshot(page);
      assert.equal(second.rows.length, 20);
      assert.notDeepEqual(filtered.rows, second.rows);

      await dashboard(page, url + "/");
      await page.getByLabel("Project name").fill("   ");
      await page.getByLabel("Region").fill("fra1");
      const invalid = page.waitForResponse(response => response.request().method() === "POST");
      await page.getByRole("button", { name: "Create project" }).click();
      const invalidStatus = (await invalid).status();
      if (!javaScriptEnabled) assert.equal(invalidStatus, 422);
      await page.getByRole("alert").getByText("Enter a project name (1–80 chars).", { exact: true }).waitFor();
      assert.equal(await page.getByLabel("Region").inputValue(), "fra1");

      const title = `QA ${browserName} ${javaScriptEnabled ? "on" : "off"}`;
      await page.getByLabel("Project name").fill(title);
      const saved = page.waitForResponse(response => response.request().method() === "POST");
      await page.getByRole("button", { name: "Create project" }).click();
      const savedStatus = (await saved).status();
      if (!javaScriptEnabled) assert.equal(savedStatus, 303);
      await page.getByRole("cell", { name: title, exact: true }).waitFor();
      await page.reload();
      const persisted = await snapshot(page);
      assert.ok(persisted.rows.some(row => row[0] === title && row[2] === "fra1"));
      assert.ok(persisted.activity.includes(`Created project ${title}`));
      results[label] = { initial, filtered, second, persisted, invalidStatus, savedStatus };
    } finally {
      await context.close();
    }
  }
  for (const stage of ["initial", "filtered", "second", "persisted"]) {
    assert.deepEqual(results.tre[stage], results.qwik[stage], `${browserName} ${stage} differs`);
  }
  append("parity.jsonl", { browser: browserName, javaScriptEnabled, pass: true, ...results });
  console.log(`PASS ${browserName} JS ${javaScriptEnabled ? "on" : "off"} dashboard, filter, pagination, validation and persistence`);
}

async function coldBrowser(browser) {
  for (let run = 0; run < browserRuns; run++) {
    for (const variant of targetOrder(run)) {
      const { context, page } = await pageFor(browser, { viewport: { width: 1280, height: 900 } });
      try {
        await page.addInitScript(() => {
          globalThis.benchLcp = null;
          if (PerformanceObserver.supportedEntryTypes.includes("largest-contentful-paint")) {
            new PerformanceObserver(list => {
              globalThis.benchLcp = list.getEntries().at(-1)?.startTime ?? null;
            }).observe({ type: "largest-contentful-paint", buffered: true });
          }
        });
        const transfer = await chromiumTransfer(context, page);
        await dashboard(page, targets[variant].url + "/");
        await page.waitForTimeout(400);
        const timings = await page.evaluate(() => {
          const nav = performance.getEntriesByType("navigation")[0];
          const executable = new Set(["", "module", "text/javascript", "application/javascript"]);
          const encoder = new TextEncoder();
          const inlineJsRawBytes = [...document.scripts]
            .filter(script => !script.hasAttribute("src") && executable.has(script.type.toLowerCase()))
            .reduce((total, script) => total + encoder.encode(script.textContent).byteLength, 0);
          return {
            ttfbMs: nav.responseStart, domContentLoadedMs: nav.domContentLoadedEventEnd,
            loadMs: nav.loadEventEnd, lcpMs: globalThis.benchLcp, inlineJsRawBytes,
          };
        });
        append("browser.jsonl", { variant, run: run + 1, ...timings, ...await transfer() });
      } finally {
        await context.close();
      }
    }
  }
}

function processSample(pid) {
  if (clockTicks !== null) {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).trim().split(/\s+/);
    const cpuUser = Number(fields[11]) / clockTicks;
    const cpuKernel = Number(fields[12]) / clockTicks;
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    const rssKiB = Number(status.match(/^VmRSS:\s+(\d+) kB$/m)?.[1]);
    const peakRssKiB = Number(status.match(/^VmHWM:\s+(\d+) kB$/m)?.[1]);
    assert.ok(Number.isFinite(cpuUser) && Number.isFinite(cpuKernel));
    assert.ok(rssKiB > 0 && peakRssKiB >= rssKiB, `Cannot sample memory of server process ${pid}`);
    return { rssKiB, peakRssKiB, cpuSeconds: cpuUser + cpuKernel, cpuUser, cpuKernel };
  }
  const proc = spawnSync("ps", ["-o", "rss=,time=", "-p", pid], { encoding: "utf8" });
  assert.equal(proc.status, 0, `Server process ${pid} is unavailable`);
  const [rss, clock] = proc.stdout.trim().split(/\s+/);
  const cpuSeconds = clock.split(":").reduce((accumulated, value) => accumulated * 60 + Number(value), 0);
  assert.ok(Number.isFinite(cpuSeconds));
  return { rssKiB: Number(rss), peakRssKiB: null, cpuSeconds };
}

async function document(url) {
  const response = await fetch(url, { headers: { "accept-encoding": "identity" }, redirect: "manual",
    signal: AbortSignal.timeout(5000) });
  assert.equal(response.status, 200);
  assert.match(response.headers.get("content-type") ?? "", /^text\/html\b/);
  const bytes = new Uint8Array(await response.arrayBuffer());
  assert.ok(bytes.byteLength > 0);
  return { htmlBytes: bytes.byteLength, htmlGzipBytes: gzipSync(bytes, { level: 6 }).byteLength };
}

async function directoryBytes(path) {
  let bytes = 0;
  for (const entry of await readdir(path, { withFileTypes: true })) {
    const child = join(path, entry.name);
    if (entry.isDirectory()) bytes += await directoryBytes(child);
    else if (entry.isFile()) bytes += (await stat(child)).size;
  }
  return bytes;
}

function buildSeconds(file) {
  const matches = [...readFileSync(join(output, file), "utf8").matchAll(/^real\s+([\d.]+)\s*$/gm)];
  assert.ok(matches.length, `Build timing missing in ${file}`);
  return Number(matches.at(-1)[1]);
}

const inputs = [
  "Cargo.lock",
  "bench/fixtures/qwik-city/bun.lock",
  "bench/fixtures/qwik-saas/seed.sql",
  "bench/fixtures/qwik-saas/src/projects.server.ts",
  "bench/fixtures/qwik-saas/src/root.tsx",
  "bench/fixtures/qwik-saas/src/routes/index.tsx",
  "packages/ui/ui.css",
  `${scratch}/app/migrations/001_saas.sql`,
  `${scratch}/app/src/routes/index.tsx`,
  `${scratch}/app/src/routes/layout.tsx`,
  `${scratch}/app/src/routes/saas.css`,
];
writeFileSync(join(output, "inputs.sha256"), inputs.map(path =>
  `${createHash("sha256").update(readFileSync(path)).digest("hex")}  ${path}\n`).join(""));

for (const name of smoke ? ["chromium"] : ["chromium", "firefox", "webkit"]) {
  const browser = await playwright[name].launch();
  try {
    for (const javaScriptEnabled of [false, true]) await parity(browser, name, javaScriptEnabled);
    if (name === "chromium") await coldBrowser(browser);
  } finally {
    await browser.close();
  }
}

const build = {
  tre: { seconds: buildSeconds("tre-build.log"), outputBytes: await directoryBytes(join(scratch, "tre")) },
  qwik: {
    seconds: buildSeconds("qwik-build.log"),
    outputBytes: await directoryBytes(join(scratch, "qwik/dist")) + await directoryBytes(join(scratch, "qwik/server")),
  },
};
writeFileSync(join(output, "build.json"), JSON.stringify(build, null, 2) + "\n");

if (dedicatedLoadCpu) {
  for (const { pid } of Object.values(targets)) {
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    const allowed = status.match(/^Cpus_allowed_list:\s*(.+)$/m)?.[1].split(",") ?? [];
    const loadCpu = Number(dedicatedLoadCpu);
    assert.ok(allowed.length && allowed.every(range => {
      const [first, last = first] = range.split("-").map(Number);
      return loadCpu < first || loadCpu > last;
    }), "The load CPU must be outside both app CPU sets");
  }
  const affinity = spawnSync("taskset", ["-a", "-p", "-c", dedicatedLoadCpu, String(process.pid)], { encoding: "utf8" });
  assert.equal(affinity.status, 0, affinity.stderr);
  writeFileSync(join(output, "load-affinity.txt"), affinity.stdout);
}

const windows = [];
for (let run = 0; run < runs; run++) {
  for (const workload of cases) {
    for (const rate of rates) {
      for (const variant of targetOrder(run)) {
        const target = targets[variant];
        const url = target.url + workload.path;
        const size = await document(url);
        for (let warmup = 0; warmup < 5; warmup++) await document(url);
        const before = processSample(target.pid);
        const samples = [];
        const result = await runOpenLoop(
          { url, rps: rate, seconds, maxInflight: 256, timeoutMs: 3000, dedicatedCpu: !!dedicatedLoadCpu,
            onSample: sample => { samples[sample.index] = sample; } },
          (address, request) => fetch(address, { ...request, headers: { "accept-encoding": "identity" } }),
        );
        const after = processSample(target.pid);
        assert.equal(samples.filter(Boolean).length, result.offered);
        const row = {
          run: run + 1, variant, workload: workload.name, ...size, ...result,
          status503: samples.filter(sample => sample.status === 503).length,
          rssBeforeKiB: before.rssKiB, rssAfterKiB: after.rssKiB,
          peakRssKiB: after.peakRssKiB,
          cpuSeconds: Number((after.cpuSeconds - before.cpuSeconds).toFixed(3)),
        };
        if (clockTicks !== null && result.successful > 0) {
          row.appUserCpuUsPerGet = (after.cpuUser - before.cpuUser) * 1e6 / result.successful;
          row.appKernelCpuUsPerGet = (after.cpuKernel - before.cpuKernel) * 1e6 / result.successful;
        }
        windows.push(row);
        append("load.jsonl", row);
        append("load-samples.jsonl", { run: row.run, variant, workload: row.workload, offeredRps: rate, samples });
        console.log(`${workload.name} ${variant} ${rate}/s: p99=${row.p99Ms} ms, ok=${row.successful}/${row.offered}`);
      }
    }
  }
}

const pairs = [];
for (let index = 0; index < windows.length; index += 2) {
  const arms = windows.slice(index, index + 2);
  const [treArm, qwikArm] = [arms.find(arm => arm.variant === "tre"), arms.find(arm => arm.variant === "qwik")];
  const blockers = [];
  if (arms.some(arm => arm.schedulerDrops > 0)) blockers.push("generator");
  if (arms.some(arm => arm.inflightDrops > 0)) blockers.push("inflight-limit");
  if (arms.some(arm => arm.badResponses + arm.timeouts + arm.transportErrors > 0)) blockers.push("request-errors");
  pairs.push({
    run: treArm.run, workload: treArm.workload, offeredRps: treArm.offeredRps,
    status: blockers.length ? blockers.join(", ") : "comparable",
    p99TreOverQwik: blockers.length || treArm.p99Ms === null || !qwikArm.p99Ms
      ? null : Number((treArm.p99Ms / qwikArm.p99Ms).toFixed(3)),
  });
}
writeFileSync(join(output, "pairs.json"), JSON.stringify(pairs, null, 2) + "\n");

const summary = [
  "# Tre SaaS vs Qwik City",
  "",
  `${smoke ? "Smoke run." : pairOrder === "ab" ? "Tre followed by Qwik in every pair." : "Reversed target order in every other pair."} Dashboard and filtered GET, plain HTTP/1.1 on loopback. Same PostgreSQL fixture, two isolated databases, one server process per framework.`,
  "",
  "| Run | Workload | Stack | Offered/s | Goodput/s | p50 ms | p95 ms | p99 ms | App errors | HTTP 503 | Max-inflight drops | Scheduler drops | RSS after KiB | Peak RSS KiB |",
  "| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
  ...windows.map(row => `| ${row.run} | ${row.workload} | ${row.variant} | ${row.offeredRps} | ${row.successfulRps} | ${row.p50Ms ?? "—"} | ${row.p95Ms ?? "—"} | ${row.p99Ms ?? "—"} | ${row.badResponses + row.timeouts + row.transportErrors} | ${row.status503} | ${row.inflightDrops} | ${row.schedulerDrops} | ${row.rssAfterKiB} | ${row.peakRssKiB ?? "—"} |`),
  "",
  "## Paired p99",
  "",
  "| Run | Workload | Offered/s | Comparison | Tre p99 / Qwik p99 |",
  "| ---: | --- | ---: | --- | ---: |",
  ...pairs.map(row => `| ${row.run} | ${row.workload} | ${row.offeredRps} | ${row.status} | ${row.p99TreOverQwik ?? "—"} |`),
  "",
  "Latency includes delay from scheduled arrival. Pairs with dropped or failed requests have no p99 comparison. On Linux, peak RSS is the process high-water mark at the end of the arm, including earlier activity.",
  "See build.json for app build time and emitted directory sizes, browser.jsonl for cold Chromium lab timings and transfer sizes, and load-samples.jsonl for arrivals.",
].join("\n");
writeFileSync(join(output, "summary.md"), summary + "\n");
assert.ok(windows.every(row => row.successful > 0), "A measured arm returned no successful HTTP responses");
