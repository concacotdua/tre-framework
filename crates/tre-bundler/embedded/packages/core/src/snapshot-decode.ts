import { MAGIC, VERSION, MAX_DEPTH, TAG, type SnapshotEntry } from "./snapshot-schema.ts";

const textDec = new TextDecoder();

export function base64urlToBytes(b64: string): Uint8Array {
  const padded = b64.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((b64.length + 3) % 4);
  const bin = atob(padded);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

class Reader {
  private view: DataView;
  private pos = 0;

  constructor(private bytes: Uint8Array) {
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  get remaining(): number {
    return this.bytes.length - this.pos;
  }

  u8(): number {
    if (this.pos + 1 > this.bytes.length) throw new Error("TRE-Q0002: unexpected EOF");
    return this.bytes[this.pos++];
  }

  u32(): number {
    if (this.pos + 4 > this.bytes.length) throw new Error("TRE-Q0002: unexpected EOF");
    const v = this.view.getUint32(this.pos, true);
    this.pos += 4;
    return v;
  }

  i64(): bigint {
    if (this.pos + 8 > this.bytes.length) throw new Error("TRE-Q0002: unexpected EOF");
    const v = this.view.getBigInt64(this.pos, true);
    this.pos += 8;
    return v;
  }

  f64(): number {
    if (this.pos + 8 > this.bytes.length) throw new Error("TRE-Q0002: unexpected EOF");
    const v = this.view.getFloat64(this.pos, true);
    this.pos += 8;
    return v;
  }

  slice(n: number): Uint8Array {
    if (this.pos + n > this.bytes.length) throw new Error("TRE-Q0002: unexpected EOF");
    const s = this.bytes.subarray(this.pos, this.pos + n);
    this.pos += n;
    return s;
  }

  str(): string {
    return textDec.decode(this.slice(this.u32()));
  }
}

export function decodeSnapshot(input: Uint8Array | string): Map<number, SnapshotEntry> {
  const bytes = typeof input === "string" ? base64urlToBytes(input) : input;
  const r = new Reader(bytes);
  for (let i = 0; i < 4; i++) {
    if (r.u8() !== MAGIC[i]) throw new Error("TRE-Q0002: invalid TRES magic");
  }
  const ver = r.u8();
  if (ver !== VERSION) throw new Error(`TRE-Q0003: unsupported TRES version ${ver}`);

  const count = r.u32();
  const out = new Map<number, SnapshotEntry>();
  for (let i = 0; i < count; i++) {
    const slot = r.u32();
    out.set(slot, readValue(r, 0));
  }
  if (r.remaining !== 0) throw new Error("TRE-Q0002: trailing bytes in snapshot");
  return out;
}

function readValue(r: Reader, depth: number): SnapshotEntry {
  if (depth >= MAX_DEPTH) throw new Error("TRE-Q0003: max snapshot depth exceeded");
  const t = r.u8();
  switch (t) {
    case TAG.NULL:
      return null;
    case TAG.FALSE:
      return false;
    case TAG.TRUE:
      return true;
    case TAG.I64: {
      const bi = r.i64();
      return bi >= BigInt(Number.MIN_SAFE_INTEGER) && bi <= BigInt(Number.MAX_SAFE_INTEGER)
        ? Number(bi)
        : bi;
    }
    case TAG.F64:
      return r.f64();
    case TAG.STRING:
      return r.str();
    case TAG.BYTES:
      return new Uint8Array(r.slice(r.u32()));
    case TAG.DATE:
      return new Date(Number(r.i64()));
    case TAG.BIGINT:
      return BigInt(r.str());
    case TAG.ARRAY: {
      const len = r.u32();
      const arr: SnapshotEntry[] = [];
      for (let i = 0; i < len; i++) arr.push(readValue(r, depth + 1));
      return arr;
    }
    case TAG.OBJECT: {
      const len = r.u32();
      const obj: { [key: string]: SnapshotEntry } = {};
      for (let i = 0; i < len; i++) obj[r.str()] = readValue(r, depth + 1);
      return obj;
    }
    case TAG.MAP: {
      const len = r.u32();
      const m = new Map<SnapshotEntry, SnapshotEntry>();
      for (let i = 0; i < len; i++) m.set(readValue(r, depth + 1), readValue(r, depth + 1));
      return m;
    }
    case TAG.SET: {
      const len = r.u32();
      const s = new Set<SnapshotEntry>();
      for (let i = 0; i < len; i++) s.add(readValue(r, depth + 1));
      return s;
    }
    case TAG.SIGNAL_REF:
      return { __tre_signal_ref: r.u32() };
    case TAG.QRL_REF:
      return { __tre_qrl_ref: r.str() };
    default:
      throw new Error(`TRE-Q0003: unknown snapshot tag 0x${t.toString(16)}`);
  }
}
