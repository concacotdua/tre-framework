import { type SnapshotEntry } from "./snapshot-schema.ts";
export declare function bytesToBase64url(bytes: Uint8Array): string;
export declare function encodeSnapshot(entries: Map<number, SnapshotEntry>): Uint8Array;
