export declare const MAGIC: number[];
export declare const VERSION = 1;
export declare const MAX_DEPTH = 64;
export declare const TAG: {
    readonly NULL: 0;
    readonly FALSE: 1;
    readonly TRUE: 2;
    readonly I64: 3;
    readonly F64: 4;
    readonly STRING: 5;
    readonly BYTES: 6;
    readonly DATE: 7;
    readonly BIGINT: 8;
    readonly ARRAY: 9;
    readonly OBJECT: 10;
    readonly MAP: 11;
    readonly SET: 12;
    readonly SIGNAL_REF: 13;
    readonly QRL_REF: 14;
};
export type SnapshotEntry = null | boolean | number | bigint | string | Uint8Array | Date | SnapshotEntry[] | {
    [key: string]: SnapshotEntry;
} | Map<SnapshotEntry, SnapshotEntry> | Set<SnapshotEntry> | {
    __tre_signal_ref: number;
} | {
    __tre_qrl_ref: string;
};
