import { type Signal, type SnapshotEntry } from "../../core/src/index.ts";
export interface LiveDeltaResult {
    topic: string;
    seq: number;
    value: SnapshotEntry;
}
interface LiveEventSource {
    addEventListener(type: string, listener: (event: Event) => void): void;
    close(): void;
}
/**
 * Decodes a `tre-delta` SSE `data:` payload (`"<topic>|<TRES base64url>"`)
 * produced by `tre-live` on the Gióng server.
 */
export declare function decodeLiveDeltaPayload(dataLine: string): LiveDeltaResult;
/**
 * Manages client-side `useLiveSignal$` reactive signals updated directly from SSE binary deltas
 * without re-rendering components or loading QRL chunks.
 */
export declare class LiveSignalRegistry {
    private signals;
    private lastSeq;
    getOrCreate(topic: string, initial?: SnapshotEntry): Signal<SnapshotEntry>;
    applyDeltaPayload(dataLine: string): LiveDeltaResult;
    /** Starts a browser EventSource and returns a disposer. The browser reconnects with its last event ID. */
    connect(topics: readonly string[], endpoint?: string, createSource?: (url: string) => LiveEventSource): () => void;
    private applyDelta;
}
export {};
