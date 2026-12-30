import test from "node:test";
import assert from "node:assert/strict";
import { backoffSeconds, ProgressThrottler, SQL } from "../index.ts";

test("backoffSeconds grows exponentially and respects cap", () => {
  assert.equal(backoffSeconds(1), 2);
  assert.equal(backoffSeconds(2), 4);
  assert.equal(backoffSeconds(3), 8);
  assert.equal(backoffSeconds(10), 300);
});

test("claim SQL atomically fails exhausted expired leases and bounds retries", () => {
  assert.match(SQL.claim, /attempts >= max_attempts/);
  assert.match(SQL.claim, /attempts < max_attempts/);
  assert.match(SQL.claim, /FOR UPDATE SKIP LOCKED/);
  assert.match(SQL.claim, /lease_token = \$3/);
});

test("heartbeat, complete, and fail fence stale workers by lease_token and live lease", () => {
  for (const query of [SQL.heartbeat, SQL.complete, SQL.fail, SQL.reportProgress, SQL.resetProgress]) {
    assert.match(query, /lease_token = \$2/);
    assert.match(query, /lease_until > now\(\)/);
  }
  assert.match(SQL.fail, /\$5::boolean/);
  assert.match(SQL.reportProgress, /pg_notify\(\$8/);
  assert.match(SQL.getProgress, /progress_completed/);
});

test("ProgressThrottler bounds 1,000 updates in 10s to <= 11 intermediate + step/terminal events", () => {
  const throttler = new ProgressThrottler(1000);
  let intermediateEmits = 0;

  // 1,000 same-step updates spread across 10,000 ms (10 ms each)
  for (let i = 0; i < 1000; i++) {
    const t = i * 10;
    const emitted = throttler.shouldEmit(
      { jobId: 42, attemptToken: "tok-1", step: "render", completed: i + 1, total: 1000 },
      t,
    );
    if (emitted) intermediateEmits++;
  }
  assert.ok(intermediateEmits <= 11, `expected <= 11 emits, got ${intermediateEmits}`);
  assert.ok(intermediateEmits >= 10, `expected >= 10 emits, got ${intermediateEmits}`);

  // Step boundary emits immediately even 1ms after previous emit
  const stepEmit = throttler.shouldEmit(
    { jobId: 42, attemptToken: "tok-1", step: "encode", completed: 0, total: null },
    10001,
  );
  assert.equal(stepEmit, true);

  // Terminal event emits immediately even 1ms after step boundary
  const terminalEmit = throttler.shouldEmit(
    { jobId: 42, attemptToken: "tok-1", step: "encode", completed: 1, total: 1, terminal: true },
    10002,
  );
  assert.equal(terminalEmit, true);
});
