-- Durable, latest-snapshot job progress for LiveRegion and external workers.
-- Keeps zero per-item history rows by default; reconnects and no-JS SSR read
-- the latest committed counts directly from tre_jobs.

ALTER TABLE tre_jobs
  ADD COLUMN IF NOT EXISTS progress_step TEXT,
  ADD COLUMN IF NOT EXISTS progress_completed INT NOT NULL DEFAULT 0,
  ADD COLUMN IF NOT EXISTS progress_total INT,
  ADD COLUMN IF NOT EXISTS progress_caption TEXT,
  ADD COLUMN IF NOT EXISTS progress_updated_at TIMESTAMPTZ,
  ADD COLUMN IF NOT EXISTS progress_notified_at TIMESTAMPTZ;
