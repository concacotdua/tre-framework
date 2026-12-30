/**
 * @tre/jobs — Durable PostgreSQL job queue primitives for Tre Framework.
 * Supports:
 * - Idempotency keys & request_id correlation
 * - Atomic expiry of exhausted leases (attempts >= max_attempts -> failed)
 * - Unique per-claim lease_token fencing (stale workers affect 0 rows)
 * - Optional job kind filtering, cancellation, and checksum receipt recovery
 * - Committed terminal notifications after applying migration 003
 */

export function backoffSeconds(attempt: number, baseSeconds = 2, maxSeconds = 300): number {
  const clamped = Math.max(1, Math.floor(attempt));
  return Math.min(maxSeconds, baseSeconds * Math.pow(2, clamped - 1));
}

export const SQL = {
  /** Enqueue a job idempotently; returns existing row if idempotency_key already exists. */
  enqueue: `
    INSERT INTO tre_jobs (kind, payload, idempotency_key, request_id, max_attempts)
    VALUES ($1, $2::jsonb, $3, $4, $5)
    ON CONFLICT (idempotency_key) DO UPDATE SET updated_at = now()
    RETURNING id, status, attempts, output_checksum
  `,

  /**
   * 1) Atomically fail any expired running jobs that have exhausted max_attempts.
   * 2) Claim the next eligible job (queued or expired running with attempts < max_attempts)
   *    optionally filtered by kind ($4 = NULL matches all kinds), issuing a fresh
   *    unique lease_token ($3) to fence stale workers.
   */
  claim: `
    WITH exhausted AS (
      UPDATE tre_jobs
      SET status = 'failed',
          lease_token = NULL,
          lease_until = NULL,
          last_error = COALESCE(last_error, 'lease expired on final attempt'),
          updated_at = now()
      WHERE status = 'running'
        AND lease_until IS NOT NULL
        AND lease_until <= now()
        AND attempts >= max_attempts
      RETURNING id
    ),
    next_job AS (
      SELECT id FROM tre_jobs
      WHERE ($4::text IS NULL OR kind = $4::text)
        AND attempts < max_attempts
        AND (
          (status = 'queued' AND run_after <= now())
          OR (status = 'running' AND lease_until IS NOT NULL AND lease_until <= now())
        )
      ORDER BY run_after ASC, id ASC
      FOR UPDATE SKIP LOCKED
      LIMIT 1
    )
    UPDATE tre_jobs j
    SET status = 'running',
        worker_id = $1,
        lease_token = $3,
        attempts = j.attempts + 1,
        lease_until = now() + ($2::int * interval '1 second'),
        heartbeat_at = now(),
        updated_at = now()
    FROM next_job
    WHERE j.id = next_job.id
    RETURNING j.id, j.kind, j.payload, j.attempts, j.max_attempts, j.lease_token, j.request_id, j.output_checksum
  `,

  /** Extend lease ONLY if lease_token matches and the lease is still live. */
  heartbeat: `
    UPDATE tre_jobs
    SET lease_until = now() + ($3::int * interval '1 second'),
        heartbeat_at = now(),
        updated_at = now()
    WHERE id = $1
      AND lease_token = $2
      AND status = 'running'
      AND lease_until > now()
    RETURNING id, lease_until
  `,

  /** Complete ONLY if lease_token matches and the lease is still live; persists output_checksum. */
  complete: `
    UPDATE tre_jobs
    SET status = 'completed',
        output_checksum = $3,
        lease_token = NULL,
        lease_until = NULL,
        updated_at = now()
    WHERE id = $1
      AND lease_token = $2
      AND status = 'running'
      AND lease_until > now()
    RETURNING id, status, output_checksum
  `,

  /**
   * Fail/retry ONLY if lease_token matches and the lease is still live.
   * When $5 (permanent) is true, marks the job 'failed' immediately without retrying.
   */
  fail: `
    UPDATE tre_jobs
    SET status = CASE WHEN $5::boolean OR attempts >= max_attempts THEN 'failed' ELSE 'queued' END,
        run_after = now() + ($4::int * interval '1 second'),
        lease_token = NULL,
        lease_until = NULL,
        last_error = $3,
        updated_at = now()
    WHERE id = $1
      AND lease_token = $2
      AND status = 'running'
      AND lease_until > now()
    RETURNING id, status, attempts, run_after
  `,

  /** Cancel a queued or running job cleanly (fences any in-flight worker commit). */
  cancel: `
    UPDATE tre_jobs
    SET status = 'cancelled',
        lease_token = NULL,
        lease_until = NULL,
        updated_at = now()
    WHERE id = $1 AND status IN ('queued', 'running')
    RETURNING id, status
  `,

  /**
   * Report durable latest-snapshot progress for a running job, fenced by lease_token.
   * Publishes a PostgreSQL NOTIFY in the same transaction on step boundaries or when
   * throttle_ms ($7) has elapsed since the previous notification.
   * Late updates after cancellation, takeover, or completion affect zero rows.
   *
   * Params: $1=id, $2=lease_token, $3=step, $4=completed, $5=total (nullable),
   *         $6=caption (nullable, redacted), $7=throttle_ms (int), $8=notify_channel
   */
  reportProgress: `
    WITH updated AS (
      UPDATE tre_jobs
      SET progress_step = $3,
          progress_completed = GREATEST(0, $4::int),
          progress_total = $5::int,
          progress_caption = $6,
          progress_updated_at = now(),
          progress_notified_at = CASE
            WHEN progress_step IS DISTINCT FROM $3
              OR progress_notified_at IS NULL
              OR now() - progress_notified_at >= ($7::int * interval '1 millisecond')
            THEN now()
            ELSE progress_notified_at
          END,
          updated_at = now()
      WHERE id = $1
        AND lease_token = $2
        AND status = 'running'
        AND lease_until > now()
      RETURNING
        id,
        progress_step,
        progress_completed,
        progress_total,
        progress_caption,
        progress_updated_at,
        (progress_notified_at = now()) AS notified
    )
    SELECT
      id,
      progress_step,
      progress_completed,
      progress_total,
      progress_caption,
      progress_updated_at,
      notified,
      CASE
        WHEN notified THEN pg_notify($8, 'job:' || id::text)
        ELSE NULL
      END AS _notified
    FROM updated
  `,

  /** Explicitly reset progress counters for a newly claimed attempt. */
  resetProgress: `
    UPDATE tre_jobs
    SET progress_step = NULL,
        progress_completed = 0,
        progress_total = NULL,
        progress_caption = NULL,
        progress_updated_at = now(),
        progress_notified_at = NULL,
        updated_at = now()
    WHERE id = $1
      AND lease_token = $2
      AND status = 'running'
      AND lease_until > now()
    RETURNING id, attempts
  `,

  /** Read the latest committed progress snapshot for reconnect and no-JS SSR. */
  getProgress: `
    SELECT
      id,
      status,
      attempts,
      progress_step,
      progress_completed,
      progress_total,
      progress_caption,
      progress_updated_at
    FROM tre_jobs
    WHERE id = $1
  `,
} as const;

export interface JobProgressUpdate {
  jobId: number | string;
  attemptToken: string;
  step: string;
  completed: number;
  total?: number | null;
  caption?: string | null;
  terminal?: boolean;
}

/**
 * Client/worker-side progress throttler.
 * Emits immediately on step transitions and terminal events, and coalesces
 * intermediate same-step updates to at most once per `throttleMs` (default 1000ms).
 * Tradeoff: lower `throttleMs` increases UI freshness at the cost of higher DB write
 * amplification; 1000ms bounds 1,000 updates over 10s to at most 11 writes.
 */
export class ProgressThrottler {
  private lastEmitMs: number | null = null;
  private lastStep: string | null = null;
  private readonly throttleMs: number;

  constructor(throttleMs = 1000) {
    this.throttleMs = throttleMs;
  }

  shouldEmit(update: JobProgressUpdate, nowMs = Date.now()): boolean {
    if (update.terminal) {
      this.lastEmitMs = nowMs;
      this.lastStep = update.step;
      return true;
    }
    if (this.lastStep === null || this.lastStep !== update.step) {
      this.lastEmitMs = nowMs;
      this.lastStep = update.step;
      return true;
    }
    if (this.lastEmitMs === null || nowMs - this.lastEmitMs >= this.throttleMs) {
      this.lastEmitMs = nowMs;
      return true;
    }
    return false;
  }

  reset(): void {
    this.lastEmitMs = null;
    this.lastStep = null;
  }
}
