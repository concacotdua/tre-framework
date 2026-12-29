import { performance } from "node:perf_hooks";
import { setImmediate } from "node:timers/promises";

function percentile(sorted, quantile) {
  if (sorted.length === 0) return null;
  return Number(sorted[Math.ceil(sorted.length * quantile) - 1].toFixed(3));
}

/** Schedules arrivals independently of request completion. Suitable for a separate load host. */
export async function runOpenLoop({ url, rps, seconds, maxInflight, timeoutMs, onSample, dedicatedCpu = false }, fetcher = fetch) {
  if (!Number.isSafeInteger(rps) || rps < 1 || !Number.isFinite(seconds) || seconds <= 0 ||
      !Number.isSafeInteger(maxInflight) || maxInflight < 1 ||
      !Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 2 ** 31 - 1) {
    throw new Error("Expected a positive integer RPS, duration, concurrency limit and timeout");
  }
  const offered = Math.floor(rps * seconds);
  if (offered < 1 || offered > 5_000_000) throw new Error("Expected 1 to 5,000,000 scheduled arrivals");
  const interval = 1000 / rps;
  const maxLag = Math.max(5, interval * 2);
  const latencies = [];
  const active = new Set();
  const startedAt = performance.now();
  let schedulerDrops = 0;
  let inflightDrops = 0;
  let badResponses = 0;
  let timeouts = 0;
  let transportErrors = 0;
  let peakSchedulerLagMs = 0;

  async function request(scheduledAt, index, lag) {
    const signal = AbortSignal.timeout(timeoutMs);
    let outcome, status, latencyMs, responseDetail;
    try {
      const response = await fetcher(url, { signal, redirect: "manual" });
      status = response.status;
      const body = await response.arrayBuffer();
      latencyMs = performance.now() - scheduledAt;
      if (status !== 200 || body.byteLength === 0) {
        badResponses++;
        outcome = "response";
        if (onSample) {
          responseDetail = {
            retryAfter: response.headers.get("retry-after"),
            bodyPrefix: new TextDecoder().decode(body.slice(0, 512)),
          };
        }
      } else {
        outcome = "ok";
        latencies.push(latencyMs);
      }
    } catch {
      outcome = signal.aborted ? "timeout" : "transport";
      if (signal.aborted) timeouts++;
      else transportErrors++;
    }
    onSample?.({ index, outcome, status, lagMs: lag, latencyMs, responseDetail });
  }

  for (let index = 0; index < offered; index++) {
    const scheduledAt = startedAt + index * interval;
    let lag = performance.now() - scheduledAt;
    while (lag < 0) {
      if (dedicatedCpu) {
        await setImmediate();
      } else {
        await Bun.sleep(Math.max(1, Math.ceil(-lag)));
      }
      lag = performance.now() - scheduledAt;
    }
    peakSchedulerLagMs = Math.max(peakSchedulerLagMs, lag);
    if (lag > maxLag) {
      schedulerDrops++;
      onSample?.({ index, outcome: "scheduler-drop", lagMs: lag });
    } else if (active.size >= maxInflight) {
      inflightDrops++;
      onSample?.({ index, outcome: "inflight-drop", lagMs: lag });
    } else {
      const pending = request(scheduledAt, index, lag).finally(() => active.delete(pending));
      active.add(pending);
    }
  }
  await Promise.all(active);
  const elapsedMs = Math.max(offered * interval, performance.now() - startedAt);
  latencies.sort((left, right) => left - right);
  return {
    url, offeredRps: rps, offered, maxInflight, timeoutMs,
    measuredMs: Number(elapsedMs.toFixed(3)),
    successful: latencies.length,
    successfulRps: Number((latencies.length * 1000 / elapsedMs).toFixed(2)),
    badResponses, timeouts, transportErrors, inflightDrops, schedulerDrops,
    peakSchedulerLagMs: Number(peakSchedulerLagMs.toFixed(3)),
    p50Ms: percentile(latencies, 0.50),
    p95Ms: percentile(latencies, 0.95),
    p99Ms: percentile(latencies, 0.99),
  };
}

if (import.meta.main) {
  const [url, rps, seconds, maxInflight = "256", timeoutMs = "2000"] = process.argv.slice(2);
  if (!url || !rps || !seconds) {
    throw new Error("Usage: bun bench/open-loop.mjs <url> <rps> <seconds> [max-inflight] [timeout-ms]");
  }
  console.log(JSON.stringify(await runOpenLoop({
    url: new URL(url).href,
    rps: Number(rps),
    seconds: Number(seconds),
    maxInflight: Number(maxInflight),
    timeoutMs: Number(timeoutMs),
  })));
}
