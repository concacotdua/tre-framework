export interface Signal<T> {
    readonly id: number;
    value: T;
    peek(): T;
    subscribe(fn: (v: T) => void): () => void;
}
/** Reads lexical variables captured across a `$()` QRL boundary. */
export declare function useLexicalScope<T extends unknown[] = unknown[]>(): T;
export declare function runWithLexicalScope<R>(scope: unknown[], fn: () => R): R;
export declare function createSignal<T>(initial: T, id?: number): Signal<T>;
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
    addEventListener(type: string, listener: (ev: {
        target: unknown;
    }) => void): void;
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
export declare function instantiateWasmQrl(wasmUrl: string, fetcher?: typeof fetch, imports?: WebAssembly.Imports): Promise<WebAssembly.Exports>;
/**
 * Resumable client navigation wrapped in `document.startViewTransition` when available.
 */
export declare function navigateWithViewTransition(swapDom: () => Promise<void> | void, docRef?: {
    startViewTransition?: (cb: () => Promise<void> | void) => {
        finished?: Promise<void>;
    };
}): Promise<void>;
/**
 * Resumability kernel: startup registers a fixed set of delegated listeners.
 * - Zero hydration on boot.
 * - Lazy-decodes `tre/bin` container snapshots only when an event targets that container.
 * - Loads QRL JS/Wasm chunks on demand and patches `[tre:t="<slot>"]` DOM text nodes directly.
 */
export declare function bootResumableKernel(doc: MinimalDocument, resolveQrl: QrlResolver, events?: string[], onHandlerError?: (error: unknown) => void): KernelHandle;
