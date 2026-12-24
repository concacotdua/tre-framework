import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { read, request } from "./request.mjs";

const slo = JSON.parse(readFileSync("/stage/candidate/app/slo.json", "utf8")).server;
const rate = slo.arrivalsPerSecond;
const previewProfile = process.env.TRE_STAGING_PREVIEW_PROFILE;
const previewProfiles = { accelerated: 18_000, "accelerated-smoke": 30 };
const releases = previewProfile ? ["candidate"] : ["previous", "candidate"];
const replicas = ["replica-a", "replica-b"];
const adminSocket = "/admin/haproxy.sock";
const pause = "/control/pause-replica-a";
const stopped = "/control/stopped-replica-a";
function admin(command, allowOutput = false) {
  return new Promise((resolve, reject) => {
    let output = "";
    const socket = connect(adminSocket, () => socket.write(`${command}\n`));
    socket.setTimeout(3000, () => socket.destroy(new Error("HAProxy admin timeout")));
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => { output += chunk; });
    socket.on("error", reject);
    socket.on("end", () => !allowOutput && output.trim() ? reject(new Error(output.trim())) : resolve(output.trim()));
  });
}

async function eventually(check, message) {
  const deadline = performance.now() + 8000;
  while (performance.now() < deadline) {
    if (await check()) return;
    await Bun.sleep(30);
  }
  throw new Error(typeof message === "function" ? message() : message);
}

async function seeAll(names, { only = false } = {}) {
  const seen = new Set();
  let last;
  await eventually(async () => {
    const item = await read(3, undefined, true);
    last = item;
    if (item.ok) {
      if (only) assert.ok(names.includes(item.replica), `Unexpected replica in soak: ${item.replica}`);
      seen.add(item.replica);
    }
    return names.every((name) => seen.has(name));
  }, () => `Missing traffic for ${names.join(", ")}; observed ${JSON.stringify([...seen])}; last probe ${JSON.stringify(last)}`);
}

async function select(names) {
  for (const name of names) await admin(`set server catalog/${name} state ready`);
  await seeAll(names);
  for (const name of ["previous", ...replicas].filter((item) => !names.includes(item))) {
    await admin(`set server catalog/${name} state maint`);
  }
}

async function checkAssets() {
  for (const release of releases) {
    const generation = readdirSync(`/stage/${release}/app/dist/_tre/releases`)[0];
    const name = `/_tre/releases/${generation}/kernel.js`;
    const response = await request(name);
    assert.equal(response.status, 200);
    assert.match(response.headers.get("cache-control"), /immutable/);
    assert.deepEqual(Buffer.from(await response.arrayBuffer()), readFileSync(`/stage/${release}/app/dist${name}`));
  }
}

async function load(seconds, target = rate, onArrival = () => {}) {
  const started = performance.now() + 30;
  const pending = new Set();
  const rows = [];
  for (let index = 0; index < seconds * target; index++) {
    const due = started + index * 1000 / target;
    while (performance.now() < due) await Bun.sleep(Math.ceil(due - performance.now()));
    onArrival(index);
    if (pending.size >= Math.max(64, Math.ceil(target * .15)) || performance.now() >= started + seconds * 1000) {
      rows.push({ index, ok: false, dropped: true });
      continue;
    }
    const item = read(index).then((result) => rows.push({ index, ...result, ms: performance.now() - due }));
    pending.add(item);
    void item.then(() => pending.delete(item));
  }
  await Promise.all(pending);
  return rows;
}

function summarize(rows) {
  const latency = rows.flatMap((row) => row.ms === undefined ? [] : [row.ms]).sort((a, b) => a - b);
  const q = (p) => latency.length ? +latency[Math.ceil(latency.length * p) - 1].toFixed(3) : null;
  const byReplica = {};
  for (const row of rows) if (row.ok) byReplica[row.replica] = (byReplica[row.replica] ?? 0) + 1;
  return { requests: rows.length, failures: rows.filter((row) => !row.ok).length,
    dropped: rows.filter((row) => row.dropped).length, p95Ms: q(.95), p99Ms: q(.99), byReplica };
}

function assertSlo(result) {
  assert.ok(result.failures / result.requests <= slo.maxErrorFraction, JSON.stringify(result));
  assert.ok(result.p95Ms !== null && result.p95Ms <= slo.maxP95Ms && result.p99Ms <= slo.maxP99Ms, JSON.stringify(result));
}

const soakMode = process.argv.includes("--soak");
const soakSeconds = Number(process.env.TRE_STAGING_SOAK_SECONDS ?? 0);
if (previewProfile) {
  assert.ok(soakMode && Object.hasOwn(previewProfiles, previewProfile) &&
    soakSeconds === previewProfiles[previewProfile], "Invalid preview load profile or duration");
  slo.arrivalsPerSecond = 300;
}
if (soakMode) {
  assert.ok(Number.isInteger(soakSeconds) && soakSeconds > 0, "Set TRE_STAGING_SOAK_SECONDS for tre-soak");
  assert.ok(!existsSync(adminSocket) && !existsSync("/control/admin.sock"), "Soak must not have an HAProxy admin socket");
} else {
  assert.equal(soakSeconds, 0, "Use the tre-soak service for continuous load");
  await eventually(() => existsSync(adminSocket), "HAProxy admin socket unavailable");
}
await seeAll(replicas, { only: soakMode });
const artifacts = Object.fromEntries(releases.map((name) =>
  [name, readFileSync(`/stage/${name}/ARCHIVE_SHA256`, "utf8").trim()]));
console.log(JSON.stringify({ type: "staging-artifacts", ...artifacts }));
if (soakMode) {
  const { runSoak } = await import("./soak.mjs");
  await checkAssets();
  await runSoak({ artifacts, durationSeconds: soakSeconds, replicas, slo, profile: previewProfile });
} else {
  try {
    await select(["previous"]);
    const rolloutLoad = load(6);
    await Bun.sleep(1000);
    await select(replicas);
    await checkAssets();
    await Bun.sleep(1200);
    await select(["previous"]);
    await checkAssets();
    const rollout = summarize(await rolloutLoad);
    console.log(JSON.stringify({ type: "staging-rollout-rollback", rate, ...rollout }));
    assertSlo(rollout);
    assert.ok(["previous", ...replicas].every((name) => rollout.byReplica[name] > 0));

    await select(replicas);
    rmSync(stopped, { force: true });
    const failoverLoad = load(8);
    await Bun.sleep(2000);
    writeFileSync(pause, "\n");
    await eventually(() => existsSync(stopped), "Replica A did not stop");
    assert.equal(readFileSync(stopped, "utf8").trim(), "137");
    const outcome = await failoverLoad;
    const before = summarize(outcome.filter((row) => row.index < 2 * rate));
    const transition = summarize(outcome.filter((row) => row.index >= 2 * rate && row.index < 4 * rate));
    const stable = summarize(outcome.filter((row) => row.index >= 4 * rate));
    console.log(JSON.stringify({ type: "staging-replica-loss", rate, before, transition, stable }));
    assertSlo(before);
    assertSlo(transition);
    assertSlo(stable);
    assert.deepEqual(Object.keys(stable.byReplica), ["replica-b"]);
    rmSync(pause);
    await seeAll(replicas);
    console.log(JSON.stringify({ type: "staging-replica-restored", replicas, pass: true }));
    if (process.env.TRE_STAGING_EXTENDED === "1") {
      const { runExtended } = await import("./verify-extended.mjs");
      await runExtended({ admin, artifacts, eventually, load, read, replicas, request, seeAll, slo, summarize });
    }
  } finally {
    rmSync(pause, { force: true });
    rmSync(stopped, { force: true });
    await select(replicas);
  }
}
