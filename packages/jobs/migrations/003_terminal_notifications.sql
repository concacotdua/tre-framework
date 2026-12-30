-- Notify listeners when a committed job first reaches a terminal state.
-- Keep existing SQL helper parameters and support non-JS workers.
CREATE OR REPLACE FUNCTION tre_jobs_notify_terminal()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM pg_notify(
    COALESCE(NULLIF(current_setting('tre.jobs_notify_channel', true), ''), 'tre_live'),
    'job:' || NEW.id::text
  );
  RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS tre_jobs_notify_terminal ON tre_jobs;
CREATE TRIGGER tre_jobs_notify_terminal
AFTER UPDATE OF status ON tre_jobs
FOR EACH ROW
WHEN (OLD.status IS DISTINCT FROM NEW.status
  AND NEW.status IN ('completed', 'failed', 'cancelled'))
EXECUTE FUNCTION tre_jobs_notify_terminal();
