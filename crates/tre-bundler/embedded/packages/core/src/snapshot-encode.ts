import { MAGIC, VERSION, MAX_DEPTH, TAG, type SnapshotEntry } from "./snapshot-schema.ts";

const textEnc = new TextEncoder();

export function bytesToBase64url(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function encodeSnapshot(entries: Map<number, SnapshotEntry>): Uint8Array {
  const chunks: number[] = [...MAGIC, VERSION];
  pushU32(chunks, entries.size);
  const sorted = [...entries.entries()].sort((a, b) => a[0] - b[0]);
  for (const [slot, val] of sorted) {
    pushU32(chunks, slot);
    writeValue(chunks, val, 0);
  }
  return new Uint8Array(chunks);
}

function writeValue(out: number[], val: SnapshotEntry, depth: number): void {
  if (depth >= MAX_DEPTH) throw new Error("TRE-Q0003: max snapshot depth exceeded");
  if (val === null || val === undefined) {
    out.push(TAG.NULL);
  } else if (typeof val === "boolean") {
    out.push(val ? TAG.TRUE : TAG.FALSE);
  } else if (typeof val === "number") {
    if (Number.isInteger(val) && Number.isSafeInteger(val)) {
      out.push(TAG.I64);
      pushI64(out, BigInt(val));
    } else {
      out.push(TAG.F64);
      const b = new Uint8Array(8);
      new DataView(b.buffer).setFloat64(0, val, true);
      out.push(...b);
    }
  } else if (typeof val === "bigint") {
    out.push(TAG.BIGINT);
    const s = textEnc.encode(val.toString());
    pushU32(out, s.length);
    out.push(...s);
  } else if (typeof val === "string") {
    out.push(TAG.STRING);
    const s = textEnc.encode(val);
    pushU32(out, s.length);
    out.push(...s);
  } else if (val instanceof Uint8Array) {
    out.push(TAG.BYTES);
    pushU32(out, val.length);
    out.push(...val);
  } else if (val instanceof Date) {
    out.push(TAG.DATE);
    pushI64(out, BigInt(val.getTime()));
  } else if (Array.isArray(val)) {
    out.push(TAG.ARRAY);
    pushU32(out, val.length);
    for (const item of val) writeValue(out, item, depth + 1);
  } else if (val instanceof Map) {
    out.push(TAG.MAP);
    pushU32(out, val.size);
    for (const [k, v] of val) {
      writeValue(out, k, depth + 1);
      writeValue(out, v, depth + 1);
    }
  } else if (val instanceof Set) {
    out.push(TAG.SET);
    pushU32(out, val.size);
    for (const item of val) writeValue(out, item, depth + 1);
  } else if (typeof val === "object" && "__tre_signal_ref" in val && typeof val.__tre_signal_ref === "number") {
    out.push(TAG.SIGNAL_REF);
    pushU32(out, val.__tre_signal_ref);
  } else if (typeof val === "object" && "__tre_qrl_ref" in val && typeof val.__tre_qrl_ref === "string") {
    out.push(TAG.QRL_REF);
    const s = textEnc.encode(val.__tre_qrl_ref);
    pushU32(out, s.length);
    out.push(...s);
  } else {
    const keys = Object.keys(val).sort();
    out.push(TAG.OBJECT);
    pushU32(out, keys.length);
    for (const k of keys) {
      const kb = textEnc.encode(k);
      pushU32(out, kb.length);
      out.push(...kb);
      writeValue(out, (val as Record<string, SnapshotEntry>)[k], depth + 1);
    }
  }
}

function pushU32(out: number[], n: number): void {
  out.push(n & 0xff, (n >>> 8) & 0xff, (n >>> 16) & 0xff, (n >>> 24) & 0xff);
}

function pushI64(out: number[], n: bigint): void {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigInt64(0, n, true);
  out.push(...b);
}
