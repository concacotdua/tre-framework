"""
Non-JS Python/SQL Worker Example for @tre/jobs Durable Rate-Limited Progress (Issue #6).

Demonstrates:
- Claiming a job with a unique lease_token
- Reporting high-frequency frame progress (e.g. 370 frames) throttled to 1s in SQL
- Publishing pg_notify('tre_live', 'job:<id>') in the same transaction
- Zero rows affected if the job was cancelled or taken over
- Reconnect & no-JS SSR reading the latest committed snapshot via LiveRegion
"""

import argparse
import os
import time
import uuid

REPORT_PROGRESS_SQL = """
WITH updated AS (
  UPDATE tre_jobs
  SET progress_step = %s,
      progress_completed = GREATEST(0, %s::int),
      progress_total = %s::int,
      progress_caption = %s,
      progress_updated_at = now(),
      progress_notified_at = CASE
        WHEN progress_step IS DISTINCT FROM %s
          OR progress_notified_at IS NULL
          OR now() - progress_notified_at >= (%s::int * interval '1 millisecond')
        THEN now()
        ELSE progress_notified_at
      END,
      updated_at = now()
  WHERE id = %s
    AND lease_token = %s
    AND status = 'running'
    AND lease_until > now()
  RETURNING id, progress_step, progress_completed, progress_total, (progress_notified_at = now()) AS notified
)
SELECT id, progress_step, progress_completed, progress_total, notified,
       CASE WHEN notified THEN pg_notify('tre_live', 'job:' || id::text) ELSE NULL END
FROM updated;
"""


FINISH_SQL = """
WITH finished AS (
  UPDATE tre_jobs
  SET status = 'completed', lease_token = NULL, lease_until = NULL, updated_at = now()
  WHERE id = %s AND lease_token = %s AND status = 'running' AND lease_until > now()
  RETURNING id
)
SELECT id, pg_notify('tre_live', 'job:' || id::text) FROM finished;
"""


def run_render_job(conn, job_id: int, lease_token: str, total_frames: int = 82) -> bool:
    """Simulate work and coalesce reports before going to PostgreSQL."""
    last_report = float("-inf")
    with conn.cursor() as cur:
        for frame in range(1, total_frames + 1):
            time.sleep(0.05)
            now = time.monotonic()
            if frame < total_frames and now - last_report < 1:
                continue
            cur.execute(
                REPORT_PROGRESS_SQL,
                ("render", frame, total_frames, f"Rendering frame {frame}/{total_frames}",
                 "render", 1000, job_id, lease_token),
            )
            row = cur.fetchone()
            conn.commit()
            if row is None:
                return False
            last_report = now

        cur.execute(FINISH_SQL, (job_id, lease_token))
        finished = cur.fetchone() is not None
        conn.commit()
        return finished


def main() -> None:
    import psycopg

    parser = argparse.ArgumentParser(description="Run the disposable Tre job progress example.")
    parser.add_argument("job_id", type=int)
    args = parser.parse_args()
    token = uuid.uuid4().hex
    with psycopg.connect(os.environ["TRE_DATABASE_URL"]) as conn:
        row = conn.execute(
            """UPDATE tre_jobs
               SET status = 'running', lease_token = %s,
                   lease_until = now() + interval '30 seconds', attempts = attempts + 1
               WHERE id = %s AND status = 'queued' AND attempts < max_attempts
               RETURNING id""",
            (token, args.job_id),
        ).fetchone()
        conn.commit()
        if row is None:
            raise SystemExit("No queued job with that ID")
        if not run_render_job(conn, args.job_id, token):
            raise SystemExit("The worker no longer owns this attempt")
        print(f"Completed job {args.job_id}")


if __name__ == "__main__":
    main()
