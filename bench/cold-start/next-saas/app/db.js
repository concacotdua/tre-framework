import pg from "pg";
let pool;
export function db() {
  return pool ??= new pg.Pool({ connectionString: process.env.DATABASE_URL, max: 2 });
}
