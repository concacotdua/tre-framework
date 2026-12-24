import { SQL } from "bun";

let pool: SQL | undefined;

function database() {
  if (pool) return pool;
  const url = process.env.TRE_QWIK_DATABASE_URL;
  if (!url) throw new Error("Set TRE_QWIK_DATABASE_URL for Task Board");
  const max = Number(process.env.TRE_DB_POOL_PER_WORKER ?? "2");
  if (!Number.isSafeInteger(max) || max < 1) throw new Error("Invalid TRE_DB_POOL_PER_WORKER");
  pool = new SQL(url, { max });
  return pool;
}

type Task = { id: string; title: string };

export async function listTasks(): Promise<Task[]> {
  const rows = await database()`SELECT id, title FROM tre_tasks ORDER BY id DESC LIMIT 100`;
  return rows.reverse().map((row: { id: number | bigint | string; title: string }) => ({
    id: String(row.id), title: row.title,
  }));
}

export async function getTask(id: string): Promise<Task | undefined> {
  const [row] = await database()`SELECT title FROM tre_tasks WHERE id = ${id}::bigint`;
  if (row) return { id: BigInt(id).toString(), title: row.title };
}

export async function createTask(title: string) {
  await database()`INSERT INTO tre_tasks (title) VALUES (${title})`;
}
