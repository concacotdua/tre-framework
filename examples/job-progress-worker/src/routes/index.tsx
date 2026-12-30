import { LiveRegion } from "@tre/live";

export async function get(ctx: any) {
  const rows = await ctx.pg.query(
    "SELECT status, progress_step AS step, progress_completed AS completed, progress_total AS total FROM tre_jobs WHERE id = 1",
    [],
  );
  const job = rows[0] ?? { status: "missing", step: null, completed: 0, total: null };
  return { message: `${job.status} · ${job.step ?? "waiting"} · ${job.completed}/${job.total ?? "unknown"}` };
}

export default function JobProgress(props: any) {
  return (
    <main>
      <h1>Render progress</h1>
      <LiveRegion id="job-progress" topic="job:1" fallbackRefresh={5}>
        <p>{props.message}</p>
      </LiveRegion>
    </main>
  );
}
