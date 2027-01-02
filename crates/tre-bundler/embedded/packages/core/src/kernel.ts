import { decodeSnapshot, type SnapshotEntry } from "./snapshot.ts";

export interface Signal<T> {
  readonly id: number;
  value: T;
  peek(): T;
  subscribe(fn: (v: T) => void): () => void;
}

let activeScope: unknown[] | null = null;

/** Reads lexical variables captured across a `$()` QRL boundary. */
export function useLexicalScope<T extends unknown[] = unknown[]>(): T {
  if (!activeScope) {
    throw new Error("TRE-Q0001: useLexicalScope() called outside a resumed QRL invocation");
  }
  return activeScope as T;
}

export function runWithLexicalScope<R>(scope: unknown[], fn: () => R): R {
  const prev = activeScope;
  activeScope = scope;
  try {
    return fn();
  } finally {
    activeScope = prev;
  }
}

export function createSignal<T>(initial: T, id = 0): Signal<T> {
  let current = initial;
  const subs = new Set<(v: T) => void>();
  return {
    id,
    get value() {
      return current;
    },
    set value(next: T) {
      if (Object.is(current, next)) return;
      current = next;
      for (const fn of subs) fn(next);
    },
    peek() {
      return current;
    },
    subscribe(fn) {
      subs.add(fn);
      return () => subs.delete(fn);
    },
  };
}

export interface MinimalElement {
  tagName?: string;
  isConnected?: boolean;
  textContent: string | null;
  getAttribute(name: string): string | null;
  setAttribute?(name: string, value: string): void;
  removeAttribute?(name: string): void;
  parentElement: MinimalElement | null;
  querySelectorAll?(selector: string): Iterable<MinimalElement>;
}

export interface MinimalDocument {
  addEventListener(type: string, listener: (ev: { target: unknown }) => void): void;
  querySelector(selector: string): MinimalElement | null;
  querySelectorAll(selector: string): Iterable<MinimalElement>;
}

export type QrlResolver = (qrlId: string) => Promise<(...args: unknown[]) => unknown>;

export interface KernelHandle {
  dispatchElementEvent(eventType: string, el: MinimalElement, eventObj?: unknown): Promise<void>;
  prepare(containers: Iterable<MinimalElement>, qrlIds: Iterable<string>): Promise<void>;
  getLoadedQrlCount(): number;
  getResumedContainers(): string[];
  getLoadedQrlIds(): string[];
  loadWasmQrl(wasmUrl: string, fetcher?: typeof fetch): Promise<WebAssembly.Exports>;
}

/**
 * Loads and instantiates a lazy `wasm$` QRL chunk on demand (0 KB at initial page load).
 */
export async function instantiateWasmQrl(
  wasmUrl: string,
  fetcher: typeof fetch = fetch,
  imports: WebAssembly.Imports = {},
): Promise<WebAssembly.Exports> {
  const resp = await fetcher(wasmUrl);
  if (!resp.ok) {
    throw new Error(`TRE-Q0001: failed to fetch Wasm QRL ${wasmUrl} (${resp.status})`);
  }
  const bytes = await resp.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, imports);
  return instance.exports;
}

/**
 * Resumable client navigation wrapped in `document.startViewTransition` when available.
 */
export async function navigateWithViewTransition(
  swapDom: () => Promise<void> | void,
  docRef: { startViewTransition?: (cb: () => Promise<void> | void) => { finished?: Promise<void> } } =
    typeof document !== "undefined" ? (document as unknown as { startViewTransition?: (cb: () => Promise<void> | void) => { finished?: Promise<void> } }) : {},
): Promise<void> {
  if (typeof docRef.startViewTransition === "function") {
    const vt = docRef.startViewTransition(swapDom);
    await vt.finished;
  } else {
    await swapDom();
  }
}

/**
 * Resumability kernel: startup registers a fixed set of delegated listeners.
 * - Zero hydration on boot.
 * - Lazy-decodes `tre/bin` container snapshots only when an event targets that container.
 * - Loads QRL JS/Wasm chunks on demand and patches `[tre:t="<slot>"]` DOM text nodes directly.
 */
export function bootResumableKernel(
  doc: MinimalDocument,
  resolveQrl: QrlResolver,
  events: string[] = ["click", "input", "change", "submit"],
  onHandlerError: (error: unknown) => void = (error) => console.error(error),
): KernelHandle {
  const containerCache = new WeakMap<MinimalElement, Map<number, Signal<SnapshotEntry>>>();
  const resumedContainerIds = new Set<string>();
  const qrlCache = new Map<string, ReturnType<QrlResolver>>();
  const loadedQrls = new Set<string>();
  const wasmCache = new Map<string, Promise<WebAssembly.Exports>>();

  function getOrResumeContainer(containerEl: MinimalElement): Map<number, Signal<SnapshotEntry>> {
    const cached = containerCache.get(containerEl);
    if (cached) return cached;

    const cid = containerEl.getAttribute("tre:container") ?? "root";
    let snapshot: string | null = null;
    for (const script of containerEl.querySelectorAll?.('script[type="tre/bin"]') ?? []) {
      if (script.getAttribute("tre:c") === cid && findContainer(script) === containerEl) {
        snapshot = script.textContent;
        break;
      }
    }
    const signals = new Map<number, Signal<SnapshotEntry>>();

    for (const [slot, val] of snapshot ? decodeSnapshot(snapshot.trim()) : []) {
      const sig = createSignal<SnapshotEntry>(val, slot);
      sig.subscribe((next) => {
        const text = next === null ? "" : String(next);
        for (const target of containerEl.querySelectorAll?.(`[tre\\:t="${slot}"]`) ?? []) {
          if (findContainer(target) === containerEl) {
            target.textContent = text;
          }
        }
        for (const target of containerEl.querySelectorAll?.(`[tre\\:a^="${slot}:"]`) ?? []) {
          if (findContainer(target) === containerEl) {
            const attrName = target.getAttribute("tre:a")?.slice(String(slot).length + 1);
            if (attrName) {
              if (next === false || next === null) target.removeAttribute?.(attrName);
              else target.setAttribute?.(attrName, next === true ? "" : text);
            }
          }
        }
      });
      signals.set(slot, sig);
    }

    containerCache.set(containerEl, signals);
    resumedContainerIds.add(cid);
    return signals;
  }

  function loadQrl(qrlId: string): ReturnType<QrlResolver> {
    let pending = qrlCache.get(qrlId);
    if (!pending) {
      pending = resolveQrl(qrlId).then((fn) => {
        loadedQrls.add(qrlId);
        return fn;
      }, (error) => {
        qrlCache.delete(qrlId);
        throw error;
      });
      qrlCache.set(qrlId, pending);
    }
    return pending;
  }

  async function dispatchElementEvent(
    eventType: string,
    startEl: MinimalElement,
    eventObj?: unknown,
  ): Promise<void> {
    let cur: MinimalElement | null = startEl;
    while (cur) {
      const attr = cur.getAttribute("tre:on");
      if (attr) {
        for (const entry of attr.split(";")) {
          const [ev, rest] = entry.split(":");
          if (ev === eventType && rest) {
            const [qrlId, slotsRaw] = rest.split("#");
            let scope: unknown[] = [];
            if (slotsRaw) {
              const signals = getOrResumeContainer(findContainer(cur) ?? cur);
              scope = slotsRaw.split(",").map((slot) => signals.get(Number(slot)));
            }
            const fn = await loadQrl(qrlId);
            if (cur.isConnected === false) return;
            await runWithLexicalScope(scope, () => fn(eventObj, cur));
            return;
          }
        }
      }
      cur = cur.parentElement;
    }
  }

  function findContainer(el: MinimalElement): MinimalElement | null {
    let cur: MinimalElement | null = el;
    while (cur) {
      if (cur.getAttribute("tre:container") !== null) return cur;
      cur = cur.parentElement;
    }
    return null;
  }

  for (const evType of events) {
    doc.addEventListener(evType, (ev) => {
      const target = ev.target as MinimalElement | null;
      if (target && typeof target.getAttribute === "function") {
        if (evType === "submit" && target.getAttribute("tre:enhance") !== null) return;
        if (evType === "click") {
          for (let el: MinimalElement | null = target; el; el = el.parentElement) {
            if (el.getAttribute("tre:nav") !== null) return;
          }
        }
        void dispatchElementEvent(evType, target, ev).catch(onHandlerError);
      }
    });
  }

  return {
    dispatchElementEvent,
    // Explicit warm-up uses the same state and module caches as a real event.
    async prepare(containers, qrlIds) {
      for (const container of containers) getOrResumeContainer(container);
      await Promise.all(Array.from(qrlIds, loadQrl));
    },
    getLoadedQrlCount: () => loadedQrls.size,
    getResumedContainers: () => [...resumedContainerIds],
    getLoadedQrlIds: () => [...loadedQrls],
    loadWasmQrl: (wasmUrl: string, fetcher: typeof fetch = fetch) => {
      let p = wasmCache.get(wasmUrl);
      if (!p) {
        p = instantiateWasmQrl(wasmUrl, fetcher).then(
          (exports) => {
            loadedQrls.add(wasmUrl);
            return exports;
          },
          (error) => {
            wasmCache.delete(wasmUrl);
            throw error;
          },
        );
        wasmCache.set(wasmUrl, p);
      }
      return p;
    },
  };
}
