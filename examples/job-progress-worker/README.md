# Durable job progress from a Python worker

Use a disposable PostgreSQL database. The example displays job ID 1 in a
LiveRegion. The worker publishes a fenced progress snapshot at most once a
second during the render, then publishes completion in the same transaction as
the terminal update. JavaScript-disabled readers get the committed snapshot
when they refresh.

From this directory, set `TRE_DATABASE_URL`, then initialize a fresh database.

```sh
tre migrate --file ../../packages/jobs/migrations/001_jobs.sql
tre migrate --file ../../packages/jobs/migrations/002_job_progress.sql
psql "$TRE_DATABASE_URL" -c "INSERT INTO tre_jobs(kind) VALUES ('demo-render') RETURNING id"
TRE_LIVE_PG_CHANNEL=tre_live tre dev src/routes
```

Install `psycopg[binary]` in a Python virtual environment. In a second terminal
with the same database URL, run:

```sh
python worker.py 1
```

The example uses a 30-second lease for a roughly four-second simulation. A
longer job must renew its lease. The worker exits when its update affects zero
rows. Only forward captions that are suitable for readers of this route.
