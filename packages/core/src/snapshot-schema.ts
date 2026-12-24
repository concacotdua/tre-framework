export const MAGIC = [0x54, 0x52, 0x45, 0x53]; // "TRES"
export const VERSION = 1;
export const MAX_DEPTH = 64;

export const TAG = {
  NULL: 0x00,
  FALSE: 0x01,
  TRUE: 0x02,
  I64: 0x03,
  F64: 0x04,
  STRING: 0x05,
  BYTES: 0x06,
  DATE: 0x07,
  BIGINT: 0x08,
  ARRAY: 0x09,
  OBJECT: 0x0a,
  MAP: 0x0b,
  SET: 0x0c,
  SIGNAL_REF: 0x0d,
  QRL_REF: 0x0e,
} as const;

export type SnapshotEntry =
  | null
  | boolean
  | number
  | bigint
  | string
  | Uint8Array
  | Date
  | SnapshotEntry[]
  | { [key: string]: SnapshotEntry }
  | Map<SnapshotEntry, SnapshotEntry>
  | Set<SnapshotEntry>
  | { __tre_signal_ref: number }
  | { __tre_qrl_ref: string };
