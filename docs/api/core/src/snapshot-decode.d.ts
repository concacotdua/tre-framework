import { type SnapshotEntry } from "./snapshot-schema.ts";
export declare function base64urlToBytes(b64: string): Uint8Array;
export declare function decodeSnapshot(input: Uint8Array | string): Map<number, SnapshotEntry>;
