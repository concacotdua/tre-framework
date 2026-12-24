import { test, expect } from "bun:test";
import { waitForCapacity } from "./soak.mjs";
import { finalArrivalGuardMs, laneArrival, waitUntil } from "./arrival-lane.mjs";

test("two lanes partition every original arrival and each lane covers the four-route mix", () => {
  const lanes = [0, 1].map(lane => Array.from({ length: 3000 }, (_, slot) => laneArrival(slot, lane, 2)));
  expect(lanes.flat().sort((a, b) => a - b)).toEqual(Array.from({ length: 6000 }, (_, slot) => slot));
  for (const arrivals of lanes) {
    expect(new Set(arrivals.slice(0, 4).map(index => index % 4)).size).toBe(4);
    expect(arrivals.every((index, i) => i === 0 || index > arrivals[i - 1])).toBe(true);
  }
});

test("the final arrival keeps its due time and survives the observed timer oversleep", async () => {
  const due = 10;
  const end = due + 5;
  const wake = async (guard, oversleep) => {
    let time = 0;
    const now = () => (time += .01);
    const sleep = async ms => { time += ms + oversleep; };
    await waitUntil(due, now, guard, sleep);
    return time;
  };

  expect(await wake(0, 6.2)).toBeGreaterThanOrEqual(end);
  const guarded = await wake(finalArrivalGuardMs, 6.2);
  expect(guarded).toBeGreaterThanOrEqual(due);
  expect(guarded).toBeLessThan(end);
  expect(await wake(finalArrivalGuardMs, 0)).toBeGreaterThanOrEqual(due);
  expect(await wake(finalArrivalGuardMs, 300)).toBeGreaterThanOrEqual(end);
});

test("replays 72 overdue arrivals without dropping them merely because 32 slots are busy", async () => {
  const pending = new Set();
  const complete = [];
  const start = performance.now() - 360;
  const end = performance.now() + 1000;
  let peak = 0;
  let dropped = 0;
  for (let index = 0; index < 72; index++) {
    const due = start + index * 5;
    if (pending.size >= 32) await waitForCapacity(pending, Math.min(end, due + 2000));
    const launched = performance.now();
    if (pending.size >= 32 || launched >= Math.min(end, due + 2000)) {
      dropped++;
      continue;
    }
    const job = Bun.sleep(20).then(() => complete.push(performance.now() - due));
    pending.add(job);
    peak = Math.max(peak, pending.size);
    void job.then(() => pending.delete(job));
  }
  await Promise.all(pending);
  expect(complete.length).toBe(72);
  expect(dropped).toBe(0);
  expect(peak).toBe(32);
  // Catch-up does not reset scheduled timestamps or erase the original lag.
  expect(Math.max(...complete)).toBeGreaterThanOrEqual(360);
});

test("a full queue cannot move an arrival past its original deadline", async () => {
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const pending = new Set();
  for (let index = 0; index < 32; index++) {
    const job = gate.then(() => index);
    pending.add(job);
    void job.then(() => pending.delete(job));
  }
  const deadline = performance.now() + 20;
  try {
    await waitForCapacity(pending, deadline);
    expect(performance.now()).toBeGreaterThanOrEqual(deadline);
    expect(pending.size).toBe(32);
  } finally {
    release();
    await Promise.all(pending);
  }
});

test("a queue with capacity returns immediately", async () => {
  const pending = new Set([new Promise(() => {})]);
  await waitForCapacity(pending, performance.now() + 2000);
  expect(pending.size).toBe(1);
});

test("diagnostic counters preserve old metric records and do not invent unavailable values", async () => {
  const { decodeProcessMetrics, deltaDiagnostics } = await import("./soak.mjs");
  const old = decodeProcessMetrics("9 100 1024 2048 10 12345 10 5 6 100");
  expect(old.cpuNs).toBe(12345);
  expect(old.rssMiB).toBe(1);
  expect(old.runQueueWaitNs).toBeNull();
  const start = decodeProcessMetrics("9 100 1024 2048 10 12345 10 5 6 100 111 -1 22 1000");
  const end = decodeProcessMetrics("9 100 1024 2048 10 22345 13 8 9 100 560 -1 21 1200");
  expect(deltaDiagnostics(start,end)).toEqual({runQueueWaitNs:449,throttledUs:null,groupPressureUs:null,vmPressureUs:200});
  expect(decodeProcessMetrics("9 100 1024")).toBeNull();
});
