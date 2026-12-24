// Bun 1.4 gives each worker its own monotonic origin. Translate once
// into the same timeline for all lanes without polling wall time per GET.
export const clockMs = () => performance.timeOrigin + performance.now();
export const inFlightLimit = 32;
export const maxScheduleLagMs = 2000;
export const traceSlowMs = 25;
export const traceLimit = 128;
export const finalArrivalGuardMs = 3;
const traceTime = value => +value.toFixed(3);
const sleepMs = ms => Bun.sleep(ms);

export async function waitUntil(due, now = clockMs, guardMs = 0, sleep = sleepMs) {
  // A timer only makes the thread runnable. Always recheck the same clock
  // before sending, and retain the original due time after a late wakeup.
  const timerDeadline = due - guardMs;
  for (let remaining = timerDeadline - now(); remaining > 0; remaining = timerDeadline - now()) {
    await sleep(Math.ceil(remaining));
  }
  // One bounded precision wait per lane per window avoids a second timer
  // wakeup close to the window boundary. Long stalls still count in full.
  if (guardMs > 0) {
    while (now() < due) {}
  }
}

export async function waitForCapacity(pending, deadline, limit = inFlightLimit, now = performance.now.bind(performance)) {
  while (pending.size >= limit) {
    const remaining = deadline - now();
    if (remaining <= 0) return;
    let timer;
    try {
      const expired = new Promise((resolve) => { timer = setTimeout(resolve, Math.ceil(remaining)); });
      await Promise.race([...pending, expired]);
    } finally {
      clearTimeout(timer);
    }
  }
}

export function laneArrival(slot, lane, lanes) {
  // Rotate ownership every two slots so both lanes exercise every route
  // in the four-request Catalog mix. The merged due times stay unchanged.
  return slot * lanes + (Math.floor(slot / 2) + lane) % lanes;
}

export async function runArrivalLane({ lane, lanes, windows, scheduledPerWindow, rate, windowMs, start, traceRun,
  read, publish }) {
  const limit = inFlightLimit / lanes;
  const perLane = scheduledPerWindow / lanes;
  if (!Number.isInteger(limit) || !Number.isInteger(perLane)) throw Error("indivisible arrival plan");
  for (let index = 0; index < windows; index++) {
    const begin = start + index * windowMs;
    const end = begin + windowMs;
    const pending = new Set();
    const latency = [];
    const launch = [];
    const response = [];
    const byReplica = { "replica-a": 0, "replica-b": 0 };
    const statuses = {};
    const drops = { inFlight: 0, deadline: 0 };
    let errors = 0;
    let longestScheduleLagMs = 0;
    let peakInFlight = 0;
    let capacityWaits = 0;
    let capacityWaitMs = 0;
    const traceTail = [];
    const traceDrops = [];
    let sentinel;
    let sentinelIndex;
    for (let slot = 0; slot < perLane; slot++) {
      const arrival = laneArrival(slot, lane, lanes);
      const requestIndex = index * scheduledPerWindow + arrival;
      const due = begin + arrival * 1000 / rate;
      await waitUntil(due, clockMs, slot === perLane - 1 ? finalArrivalGuardMs : 0);
      const woke = clockMs();
      let now = woke;
      if (pending.size >= limit) {
        capacityWaits++;
        await waitForCapacity(pending, Math.min(end, due + maxScheduleLagMs), limit, clockMs);
        now = clockMs();
        capacityWaitMs += now - woke;
      }
      longestScheduleLagMs = Math.max(longestScheduleLagMs, now - due);
      if (pending.size >= limit) {
        drops.inFlight++;
        if (traceRun && traceDrops.length < traceLimit) {
          traceDrops.push({ requestIndex, dueMs: traceTime(due), wokeMs: traceTime(woke),
            decisionMs: traceTime(now), reason: "in-flight" });
        }
        continue;
      }
      if (now >= end || now - due >= maxScheduleLagMs) {
        drops.deadline++;
        if (traceRun && traceDrops.length < traceLimit) {
          traceDrops.push({ requestIndex, dueMs: traceTime(due), wokeMs: traceTime(woke),
            decisionMs: traceTime(now), reason: now >= end ? "window-end" : "schedule-deadline" });
        }
        continue;
      }
      launch.push(now - due);
      sentinelIndex ??= requestIndex;
      // A failure is counted even if it happened after fetch resolved its
      // headers. No transfer or gzip validation can elide this arrival.
      const item = read(requestIndex, traceRun ? `${traceRun}-${requestIndex}` : undefined).then(reply => {
        const complete = clockMs();
        const ok = reply.ok && Object.hasOwn(byReplica, reply.replica);
        latency.push(complete - due);
        response.push(complete - now);
        if (traceRun && (requestIndex === sentinelIndex || !ok || complete - due >= traceSlowMs)) {
          const sample = { requestIndex, dueMs: traceTime(due), wokeMs: traceTime(woke),
            dispatchMs: traceTime(now), completeMs: traceTime(complete), status: reply.status, ok };
          if (requestIndex === sentinelIndex) sentinel = sample;
          if (!ok || complete - due >= traceSlowMs) traceTail.push(sample);
        }
        if (ok) byReplica[reply.replica]++;
        else { errors++; statuses[reply.status] = (statuses[reply.status] ?? 0) + 1; }
      });
      pending.add(item);
      peakInFlight = Math.max(peakInFlight, pending.size);
      void item.then(() => pending.delete(item));
    }
    await waitUntil(end);
    await Promise.all(pending);
    traceTail.sort((a, b) => (b.completeMs - b.dueMs) - (a.completeMs - a.dueMs));
    publish({ lane, index, requests: perLane, latency, launch, response, byReplica, statuses, drops,
      errors, longestScheduleLagMs, peakInFlight, capacityWaits, capacityWaitMs,
      trace: { sentinel, lateOrFailed: traceTail.length, tail: traceTail.slice(0, traceLimit), dropped: traceDrops } });
  }
}
