import assert from "node:assert/strict";
import { appendFileSync, existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { SQL } from "bun";

const windowSeconds = 30;
const memoryBudgetMiB = 16;
const driftBudgetMiB = 2;
const descriptorDriftBudget = 4;
const recoveryBudgetMs = 5000;
const round = (number) => +number.toFixed(3);

function snapshot(name) {
  try {
    const [pid, startTicks, rssKiB, peakKiB, fd] = readFileSync(`/control/metrics-${name}`, "utf8").trim().split(/\s+/).map(Number);
    if (pid > 0 && startTicks > 0 && rssKiB > 0 && peakKiB >= rssKiB && fd > 0) {
      return { pid, startTicks, rssMiB: round(rssKiB / 1024), peakMiB: round(peakKiB / 1024), fd };
    }
  } catch (error) { if (error.code !== "ENOENT") throw error; }
  return null;
}

function delta(after, before) {
  return Object.fromEntries(Object.entries(after).map(([key, value]) => [key, value - before[key]]));
}

async function checkSecurity(request) {
  let certError;
  try { await (await request("/_tre/ready", { tls: undefined, keepalive: false })).text(); }
  catch (error) { certError = error; }
  assert.match(String(certError?.code ?? certError), /CERT|SELF_SIGNED|certificate/i);
  const forbidden = await request("/", { method: "POST", body: "stage=readonly" });
  await forbidden.text();
  assert.ok([404, 405].includes(forbidden.status), `Catalog accepted POST / with ${forbidden.status}`);

  const database = new SQL({ url: process.env.TRE_STAGING_AUDIT_DATABASE_URL, max: 1, connectionTimeout: 2 });
  try {
    const [role] = await database`SELECT current_user::text AS role,
      has_table_privilege(current_user, 'giong_catalog_modules', 'SELECT') AS can_read,
      has_table_privilege(current_user, 'giong_catalog_modules', 'INSERT,UPDATE,DELETE,TRUNCATE') AS can_write,
      has_schema_privilege(current_user, 'public', 'CREATE') AS can_create`;
    assert.deepEqual({ ...role }, { role: "catalog_reader", can_read: true, can_write: false, can_create: false });
    return { untrustedCertificateRejected: true, postStatus: forbidden.status, database: role };
  } finally { await database.close(); }
}

export async function runExtended({ admin, artifacts, eventually, load, read, replicas, request, seeAll, slo, summarize }) {
  const output = mkdtempSync("/results/run.");
  const record = (type, fields) => {
    const line = JSON.stringify({ type, ...fields });
    appendFileSync(`${output}/verification.jsonl`, `${line}\n`);
    console.log(line);
  };
  const resources = () => Object.fromEntries(replicas.map((name) => [name, snapshot(name)]));
  const nominal = slo.arrivalsPerSecond;
  const plan = [{ target: nominal, seconds: 300 }, { target: 800, seconds: 90 }, { target: 1200, seconds: 60 }];
  const phases = [["KILL", replicas[0], nominal], ["KILL", replicas[1], nominal],
    ["TERM", replicas[0], nominal], ["TERM", replicas[1], nominal],
    ["KILL", replicas[0], 800], ["KILL", replicas[1], 800]];
  record("dense-plan", { output, artifacts, plan, rounds: phases.length, memoryBudgetMiB, driftBudgetMiB,
    descriptorDriftBudget, recoveryBudgetMs, kernel: readFileSync("/proc/sys/kernel/osrelease", "utf8").trim() });
  const failed = [];
  try { record("security-contract", { pass: true, ...await checkSecurity(request) }); }
  catch (error) { record("security-contract", { pass: false, error: String(error) }); failed.push("security-contract"); }
  await eventually(() => Object.values(resources()).every(Boolean), "Missing process RAM samples");
  await load(15, nominal);
  const initial = resources();
  const peakByReplica = Object.fromEntries(replicas.map((name) => [name, initial[name].peakMiB]));
  const windowPass = (result, target, seconds) => result.requests === target * seconds &&
    (result.requests - result.dropped) / result.requests >= slo.minAchievedRateFraction &&
    result.failures / result.requests <= slo.maxErrorFraction &&
    result.p95Ms !== null && result.p95Ms <= slo.maxP95Ms && result.p99Ms <= slo.maxP99Ms;

  for (const { target, seconds } of plan) {
    const windows = [];
    for (let offset = 0; offset < seconds; offset += windowSeconds) {
      const result = summarize(await load(windowSeconds, target));
      const ram = resources();
      const memoryPass = replicas.every((name) => {
        if (!ram[name]) return false;
        peakByReplica[name] = Math.max(peakByReplica[name], ram[name].peakMiB);
        return ram[name].startTicks === initial[name].startTicks && ram[name].peakMiB <= memoryBudgetMiB;
      });
      const pass = windowPass(result, target, windowSeconds) && memoryPass && replicas.every((name) => result.byReplica[name] > 0);
      windows.push({ requests: result.requests, failures: result.failures, dropped: result.dropped, p99Ms: result.p99Ms, pass });
      record("dense-window", { target, offset, seconds: windowSeconds, ...result, ram, pass });
    }
    const pass = windows.every((window) => window.pass);
    const sum = (key) => windows.reduce((total, window) => total + window[key], 0);
    record("dense-stage", { target, seconds, requests: sum("requests"), failures: sum("failures"), dropped: sum("dropped"),
      worstWindowP99Ms: Math.max(...windows.map((window) => window.p99Ms ?? Infinity)), pass });
    if (!pass) failed.push(`steady-${target}`);
  }
  await load(15, nominal);
  const final = resources();
  const drift = Object.fromEntries(replicas.map((name) => [name, initial[name] && final[name] ? {
    rssMiB: round(final[name].rssMiB - initial[name].rssMiB), fd: final[name].fd - initial[name].fd,
  } : null]));
  const memoryPass = replicas.every((name) => drift[name] && drift[name].rssMiB <= driftBudgetMiB && drift[name].fd <= descriptorDriftBudget);
  record("dense-memory", { initial, final, peakByReplica, drift, pass: memoryPass });
  if (!memoryPass) failed.push("memory-drift");

  async function counters() {
    const [header, ...lines] = (await admin("show stat", true)).split("\n");
    const fields = header.replace(/^#\s*/, "").split(",");
    const row = lines.map((line) => line.split(",")).find((parts) => parts[0] === "catalog" && parts[1] === "BACKEND");
    assert.ok(row && ["wretr", "wredis"].every((key) => fields.includes(key)), "Missing HAProxy retry counters");
    return { retries: Number(row[fields.indexOf("wretr")]), redispatches: Number(row[fields.indexOf("wredis")]) };
  }

  for (const [signal, targetReplica, target] of phases) {
    const survivor = replicas.find((name) => name !== targetReplica);
    const pause = `/control/pause-${targetReplica}`;
    const stopped = `/control/stopped-${targetReplica}`;
    const roundName = `${signal.toLowerCase()}-${targetReplica}-${target}`;
    const startCounters = await counters();
    const started = performance.now();
    rmSync(stopped, { force: true });
    let sentAt = 0;
    try {
      const rows = await load(9, target, (index) => {
        if (index !== 2 * target) return;
        sentAt = performance.now();
        writeFileSync(`${pause}.request`, `${signal}\n`);
        renameSync(`${pause}.request`, pause);
      });
      const before = summarize(rows.filter((row) => row.index < 2 * target));
      const transition = summarize(rows.filter((row) => row.index >= 2 * target && row.index < 4 * target));
      const steady = summarize(rows.filter((row) => row.index >= 4 * target));
      const status = existsSync(stopped) ? Number(readFileSync(stopped, "utf8").trim()) : null;
      const during = delta(await counters(), startCounters);
      const resumeAt = performance.now();
      rmSync(pause, { force: true });
      await seeAll(replicas);
      await eventually(() => replicas.every((name) => snapshot(name)), "RAM sampling did not resume");
      const rejoinMs = round(performance.now() - resumeAt);
      const ram = resources();
      const pass = status === (signal === "KILL" ? 137 : 0) && replicas.every((name) => before.byReplica[name] > 0) &&
        windowPass(before, target, 2) && windowPass(transition, target, 2) && windowPass(steady, target, 5) &&
        Object.keys(steady.byReplica).length === 1 && steady.byReplica[survivor] > 0 &&
        rejoinMs <= recoveryBudgetMs && replicas.every((name) => ram[name]?.peakMiB <= memoryBudgetMiB);
      record("dense-failover", { name: roundName, target, status, signalAtMs: round(sentAt - started),
        before, transition, steady, rejoinMs, ...during, ram, pass });
      if (!pass) failed.push(roundName);
    } catch (error) {
      failed.push(roundName);
      record("dense-failover", { name: roundName, pass: false, error: String(error) });
    } finally {
      rmSync(pause, { force: true });
      rmSync(`${pause}.request`, { force: true });
      rmSync(stopped, { force: true });
      await seeAll(replicas);
    }
  }
  assert.ok((await read(0)).ok, "Catalog is not healthy after extended verification");
  record("dense-result", { pass: failed.length === 0, failed });
  assert.deepEqual(failed, []);
}
