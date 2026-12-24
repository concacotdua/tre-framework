import { createSignal, decodeSnapshot, type Signal, type SnapshotEntry } from "../../core/src/index.ts";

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
export function decodeLiveDeltaPayload(dataLine: string): LiveDeltaResult {
  const sep = dataLine.indexOf("|");
  if (sep <= 0) {
    throw new Error("TRE-Q0401: malformed live delta payload (missing `topic|payload`)");
  }
  const topic = dataLine.slice(0, sep);
  const b64 = dataLine.slice(sep + 1).trim();
  const decoded = decodeSnapshot(b64);
  const value = decoded.get(0) ?? null;
  const rawSeq = decoded.get(1);
  const seq = typeof rawSeq === "number" || typeof rawSeq === "bigint" ? Number(rawSeq) : NaN;
  if (!Number.isSafeInteger(seq) || seq < 0) {
    throw new Error("TRE-Q0401: invalid live sequence");
  }
  return { topic, seq, value };
}

/**
 * Manages client-side `useLiveSignal$` reactive signals updated directly from SSE binary deltas
 * without re-rendering components or loading QRL chunks.
 */
export class LiveSignalRegistry {
  private signals = new Map<string, Signal<SnapshotEntry>>();
  private lastSeq = new Map<string, number>();

  getOrCreate(topic: string, initial: SnapshotEntry = null): Signal<SnapshotEntry> {
    let sig = this.signals.get(topic);
    if (!sig) {
      sig = createSignal<SnapshotEntry>(initial);
      this.signals.set(topic, sig);
    }
    return sig;
  }

  applyDeltaPayload(dataLine: string): LiveDeltaResult {
    const res = decodeLiveDeltaPayload(dataLine);
    this.applyDelta(res);
    return res;
  }

  /** Starts a browser EventSource and returns a disposer. The browser reconnects with its last event ID. */
  connect(
    topics: readonly string[],
    endpoint = "/_tre/live",
    createSource: (url: string) => LiveEventSource = (url) => new EventSource(url),
  ): () => void {
    const selected = new Set(topics);
    const encoder = new TextEncoder();
    if (selected.size === 0 || selected.size > 32 || [...selected].some(
      (topic) => topic.length === 0 || encoder.encode(topic).length > 128 || /[\u0000-\u001f\u007f-\u009f,|]/u.test(topic),
    )) {
      throw new Error("TRE-Q0401: invalid live topics");
    }
    const url = new URL(endpoint, typeof location === "undefined" ? undefined : location.href);
    url.searchParams.set("topics", [...selected].join(","));
    const source = createSource(url.href);
    source.addEventListener("tre-delta", (event) => {
      if (!(event instanceof MessageEvent) || typeof event.data !== "string") return;
      let delta: LiveDeltaResult;
      try { delta = decodeLiveDeltaPayload(event.data); }
      catch { return; }
      if (selected.has(delta.topic)) this.applyDelta(delta);
    });
    source.addEventListener("tre-reset", () => {
      for (const topic of selected) {
        this.lastSeq.delete(topic);
        const signal = this.signals.get(topic);
        if (signal) signal.value = null;
      }
    });
    return () => source.close();
  }

  private applyDelta(res: LiveDeltaResult): void {
    const prev = this.lastSeq.get(res.topic) ?? -1;
    if (res.seq > prev) {
      this.lastSeq.set(res.topic, res.seq);
      const sig = this.getOrCreate(res.topic, res.value);
      sig.value = res.value;
    }
  }
}
