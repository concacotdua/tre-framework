import { readFileSync } from "node:fs";
import { join } from "node:path";
import postgres from "postgres";

const stateKey = Symbol.for("tre.cart.benchmark.database");
const idPattern = /^[1-9]\d{0,17}$/;
const revisionPattern = /^\d{1,18}$/;

function state() {
  if (!globalThis[stateKey]) {
    const directory = process.env.TRE_CART_SQL_DIR;
    const url = process.env.TRE_DATABASE_URL;
    if (!directory || !url) throw new Error("Cart benchmark requires TRE_CART_SQL_DIR and TRE_DATABASE_URL");
    globalThis[stateKey] = {
      db: postgres(url, { max: 2, idle_timeout: 0 }),
      read: readFileSync(join(directory, "read-cart.sql"), "utf8"),
      change: readFileSync(join(directory, "change-quantity.sql"), "utf8"),
      counts: { selects: 0, updates: 0 },
    };
  }
  return globalThis[stateKey];
}

function line(row) {
  return { id: row.item_id, name: row.name, price: row.price, quantity: row.quantity, revision: row.item_revision };
}

function summary(row) {
  return { id: row.cart_id, totalCents: Number(row.total_cents), revision: row.revision };
}

export async function readCart(id) {
  if (typeof id !== "string" || !idPattern.test(id)) return null;
  const { db, read, counts } = state();
  counts.selects++;
  const rows = await db.unsafe(read, [id], { prepare: true });
  return rows.length ? { lines: rows.filter((row) => row.item_id !== null).map(line), summary: summary(rows[0]) } : null;
}

export async function changeQuantity(encoded) {
  const invalid = { status: 422, message: "Invalid cart, item, revision or quantity." };
  if (typeof encoded !== "string" || encoded.length > 160) return invalid;
  const fields = new URLSearchParams(encoded);
  const cart = fields.get("cart");
  const item = fields.get("item");
  const revision = fields.get("revision");
  const quantity = fields.get("quantity");
  if (![cart, item].every((id) => idPattern.test(id ?? "")) ||
      !revisionPattern.test(revision ?? "") || !/^[1-9]$/.test(quantity ?? "")) return invalid;
  const { db, change, counts } = state();
  counts.updates++;
  const [row] = await db.unsafe(change, [cart, item, Number(quantity), revision], { prepare: true });
  return row
    ? { status: 200, line: line(row), summary: summary(row) }
    : { status: 409, message: "This item changed. Reload the cart before saving." };
}

export async function nativeSubmit(request, id) {
  const expected = process.env.TRE_CART_PUBLIC_ORIGIN ?? new URL(request.url).origin;
  const origin = request.headers.get("origin");
  const site = request.headers.get("sec-fetch-site");
  if (site === "cross-site" || (origin ? origin !== expected : site !== "same-origin")) {
    return new Response("Expected a same-origin submission", { status: 403 });
  }
  const data = await request.formData();
  const encoded = new URLSearchParams(data);
  encoded.set("cart", id);
  const result = await changeQuantity(String(encoded));
  return result.status === 200
    ? new Response(null, { status: 303, headers: { location: `/carts/${id}`, "cache-control": "no-store" } })
    : new Response(result.message, { status: result.status });
}

export function queryCounts() {
  return Response.json(state().counts, { headers: { "cache-control": "no-store" } });
}
