import { describe, expect, test } from "bun:test";
import {
  bootResumableKernel,
  bytesToBase64url,
  decodeSnapshot,
  encodeSnapshot,
  navigateWithViewTransition,
  useLexicalScope,
  type MinimalDocument,
  type MinimalElement,
  type Signal,
  type SnapshotEntry,
} from "../src/index.ts";
import { LiveSignalRegistry } from "../../live/src/index.ts";
import { createSyncedStore } from "../../crdt/src/index.ts";
import { TreHttpError, treActionFetch } from "../../city/src/index.ts";
import { collectBrowserInspectSnapshot } from "../../dev-bridge/src/index.ts";

describe("@tre/core binary snapshot codec (TRES v1)", () => {
  test("roundtrips all supported types identically", () => {
    const input = new Map<number, SnapshotEntry>([
      [0, null],
      [1, true],
      [2, false],
      [3, -42000000000],
      [4, 12.75],
      [5, "Tre Framework 🎋"],
      [6, new Uint8Array([0, 1, 2, 255])],
      [7, new Date(1795000000123)],
      [8, -98765432109876543210987654321n],
      [9, [1, "two", { __tre_signal_ref: 42 }]],
      [10, { name: "Thánh Gióng", power: 9001 }],
      [11, new Map<SnapshotEntry, SnapshotEntry>([["k", { __tre_qrl_ref: "c_0123456789abcdef#0" }]])],
      [12, new Set<SnapshotEntry>([7, 8])],
    ]);

    const encoded = encodeSnapshot(input);
    const b64 = bytesToBase64url(encoded);
    expect(b64.includes("=")).toBe(false);

    const decoded = decodeSnapshot(b64);
    expect(decoded.get(0)).toBeNull();
    expect(decoded.get(1)).toBe(true);
    expect(decoded.get(2)).toBe(false);
    expect(decoded.get(3)).toBe(-42000000000);
    expect(decoded.get(4)).toBe(12.75);
    expect(decoded.get(5)).toBe("Tre Framework 🎋");
    expect(Array.from(decoded.get(6) as Uint8Array)).toEqual([0, 1, 2, 255]);
    expect((decoded.get(7) as Date).getTime()).toBe(1795000000123);
    expect(decoded.get(8)).toBe(-98765432109876543210987654321n);
    expect(decoded.get(10)).toEqual({ name: "Thánh Gióng", power: 9001 });
    expect((decoded.get(11) as Map<SnapshotEntry, SnapshotEntry>).get("k")).toEqual({
      __tre_qrl_ref: "c_0123456789abcdef#0",
    });
    expect(Array.from(decoded.get(12) as Set<SnapshotEntry>)).toEqual([7, 8]);
  });

  test("rejects corrupt header with TRE-Q0002", () => {
    expect(() => decodeSnapshot(new Uint8Array([1, 2, 3, 4]))).toThrow("TRE-Q0002");
  });

  test("decodes and re-encodes exact golden TRES vector from Rust tre-core byte-for-byte", () => {
    const rustGoldenB64 =
      "VFJFUwEFAAAAAAAAAAMqAAAAAAAAAAEAAAAFCAAAAFRyZSDwn46LAgAAAAIDAAAABwBo5c-LAQAABAAAAAYDAAAAAQID";
    const decoded = decodeSnapshot(rustGoldenB64);
    expect(decoded.get(0)).toBe(42);
    expect(decoded.get(1)).toBe("Tre 🎋");
    expect(decoded.get(2)).toBe(true);
    expect((decoded.get(3) as Date).getTime()).toBe(1700000000000);
    expect(Array.from(decoded.get(4) as Uint8Array)).toEqual([1, 2, 3]);
    expect(bytesToBase64url(encodeSnapshot(decoded))).toBe(rustGoldenB64);
  });
});

describe("@tre/core O(1) resumability kernel", () => {
  test("boots with 0 QRLs loaded, resumes lazily on click, and patches DOM signal", async () => {
    const snapB64 = bytesToBase64url(encodeSnapshot(new Map([[0, 5]])));

    const listeners = new Map<string, (ev: { target: unknown }) => void>();
    const span: MinimalElement = {
      textContent: "5",
      getAttribute: (n) => (n === "tre:t" ? "0" : null),
      parentElement: null,
    };
    const button: MinimalElement = {
      textContent: null,
      getAttribute: (n) => (n === "tre:on" ? "click:c_counter#0" : null),
      parentElement: null,
    };
    const container: MinimalElement = {
      textContent: null,
      getAttribute: (n) => (n === "tre:container" ? "root" : null),
      parentElement: null,
    };
    button.parentElement = container;
    span.parentElement = button;

    const scriptEl: MinimalElement = {
      textContent: snapB64,
      getAttribute: (n) => (n === "tre:c" ? "root" : null),
      parentElement: container,
    };
    container.querySelectorAll = (selector) =>
      selector === 'script[type="tre/bin"]' ? [scriptEl] : [span];

    const doc: MinimalDocument = {
      addEventListener: (type, fn) => listeners.set(type, fn),
      querySelector: (sel) => (sel.includes('tre\\:c="root"') ? scriptEl : null),
      querySelectorAll: (sel) => (sel === '[tre\\:t="0"]' ? [span] : []),
    };

    const kernel = bootResumableKernel(doc, async (id) => {
      expect(id).toBe("c_counter");
      return () => {
        const [count] = useLexicalScope<[Signal<number>]>();
        count.value += 1;
      };
    });

    // Zero QRLs loaded on boot (O(1) resumability)
    expect(kernel.getLoadedQrlCount()).toBe(0);

    // Simulate click on child span inside button
    await kernel.dispatchElementEvent("click", span);
    expect(kernel.getLoadedQrlCount()).toBe(1);
    expect(span.textContent).toBe("6");
  });

  test("runs capture-free handlers without scanning or decoding the container", async () => {
    const container: MinimalElement = {
      parentElement: null,
      textContent: null,
      getAttribute: (name) => name === "tre:container" ? "root" : null,
      querySelectorAll: () => { throw new Error("capture-free QRL scanned its container"); },
    };
    const button: MinimalElement = {
      parentElement: container,
      textContent: null,
      getAttribute: (name) => name === "tre:on" ? "click:uncaptured" : null,
    };
    const doc: MinimalDocument = {
      addEventListener: () => {},
      querySelector: () => null,
      querySelectorAll: () => [],
    };
    let calls = 0;
    const kernel = bootResumableKernel(doc, async () => () => {
      expect(useLexicalScope()).toEqual([]);
      calls++;
    });

    await kernel.dispatchElementEvent("click", button);
    expect(calls).toBe(1);
    expect(kernel.getLoadedQrlCount()).toBe(1);
    expect(kernel.getResumedContainers()).toEqual([]);
  });

  test("skips a lazy handler if its element was removed while the chunk loaded", async () => {
    const button: MinimalElement = {
      textContent: null,
      parentElement: null,
      isConnected: true,
      getAttribute: (name) => name === "tre:on" ? "click:slow" : null,
    };
    const doc: MinimalDocument = {
      addEventListener() {},
      querySelector: () => null,
      querySelectorAll: () => [],
    };
    let calls = 0;
    const kernel = bootResumableKernel(doc, async () => () => { calls++; });
    const dispatch = kernel.dispatchElementEvent("click", button);
    button.isConnected = false;
    await dispatch;
    expect(calls).toBe(0);
  });

  test("two container instances sharing a slot isolate state and coalesce handler imports", async () => {
    function instance(initial: number) {
      const container: MinimalElement = {
        textContent: null,
        parentElement: null,
        getAttribute: (name) => name === "tre:container" ? "same" : null,
      };
      const snapshot: MinimalElement = {
        textContent: bytesToBase64url(encodeSnapshot(new Map([[1, initial]]))),
        parentElement: container,
        getAttribute: (name) => name === "tre:c" ? "same" : null,
      };
      const output: MinimalElement = {
        textContent: String(initial),
        parentElement: container,
        getAttribute: () => null,
      };
      const button: MinimalElement = {
        textContent: null,
        parentElement: container,
        getAttribute: (name) => name === "tre:on" ? "click:inc#1" : null,
      };
      container.querySelectorAll = (selector) => selector.startsWith("script") ? [snapshot] : [output];
      return { button, container, output };
    }

    const first = instance(42);
    const nested = instance(5);
    nested.container.parentElement = first.container;
    const query = first.container.querySelectorAll!;
    first.container.querySelectorAll = (selector) => selector.startsWith("script")
      ? query(selector)
      : [first.output, nested.output];

    const doc: MinimalDocument = {
      addEventListener: () => {},
      querySelector: () => { throw new Error("unexpected document lookup"); },
      querySelectorAll: () => { throw new Error("unexpected document lookup"); },
    };
    let imports = 0;
    const kernel = bootResumableKernel(doc, async () => {
      imports++;
      return () => {
        const [count] = useLexicalScope<[Signal<number>]>();
        count.value++;
      };
    });

    await Promise.all([
      kernel.dispatchElementEvent("click", first.button),
      kernel.dispatchElementEvent("click", first.button),
    ]);
    expect(first.output.textContent).toBe("44");
    expect(nested.output.textContent).toBe("5");
    await kernel.dispatchElementEvent("click", nested.button);
    expect(nested.output.textContent).toBe("6");
    expect(first.output.textContent).toBe("44");
    expect(imports).toBe(1);
  });

  test("minified resumability kernel + snapshot decoder stays under 2.5 KB gzipped", async () => {
    const build = await Bun.build({
      entrypoints: [new URL("../src/kernel.ts", import.meta.url).pathname],
      minify: true,
      target: "browser",
    });
    expect(build.success).toBe(true);
    const code = await build.outputs[0].arrayBuffer();
    const gz = Bun.gzipSync(new Uint8Array(code));
    expect(gz.byteLength).toBeLessThan(2500);
  });
});

describe("@tre/live, @tre/crdt & @tre/city", () => {
  test("LiveSignalRegistry decodes TRES delta payloads and ignores stale sequences", () => {
    const reg = new LiveSignalRegistry();
    const sig = reg.getOrCreate("ticker:btc", 90000);

    const payload1 = `ticker:btc|${bytesToBase64url(encodeSnapshot(new Map([[0, 95500], [1, 2]])))}`;
    reg.applyDeltaPayload(payload1);
    expect(sig.value).toBe(95500);

    // Stale seq=1 ignored
    const stale = `ticker:btc|${bytesToBase64url(encodeSnapshot(new Map([[0, 80000], [1, 1]])))}`;
    reg.applyDeltaPayload(stale);
    expect(sig.value).toBe(95500);
  });

  test("LiveSignalRegistry accepts a new sequence after an EventSource reset", () => {
    const reg = new LiveSignalRegistry();
    const events = new EventTarget();
    let closed = false;
    const stop = reg.connect(["orders", "ticker:btc"], "https://example.test/_tre/live?mode=raw", (url) => {
      expect(new URL(url).searchParams.get("topics")).toBe("orders,ticker:btc");
      expect(new URL(url).searchParams.get("mode")).toBe("raw");
      return { addEventListener: events.addEventListener.bind(events), close: () => { closed = true; } };
    });
    const send = (topic: string, seq: number, value: number) => {
      const data = `${topic}|${bytesToBase64url(encodeSnapshot(new Map([[0, value], [1, seq]])))}`;
      events.dispatchEvent(new MessageEvent("tre-delta", { data }));
    };
    const orders = reg.getOrCreate("orders");
    const separate = reg.getOrCreate("other", 42);
    send("orders", 10, 999);
    send("orders", 10, 800);
    send("other", 11, 1);
    events.dispatchEvent(new MessageEvent("tre-delta", { data: "orders|invalid" }));
    expect(orders.value).toBe(999);
    expect(separate.value).toBe(42);
    events.dispatchEvent(new MessageEvent("tre-reset", { data: "resync" }));
    expect(orders.value).toBeNull();
    send("orders", 0, 5);
    expect(orders.value).toBe(5);
    expect(separate.value).toBe(42);
    stop();
    expect(closed).toBe(true);
  });

  test("SyncedStore CRDT converges deterministically after offline divergence", () => {
    const clientA = createSyncedStore<{ title: string; count: number; tag?: string }>("replica-a", {
      title: "Init",
      count: 1,
    });
    const clientB = createSyncedStore<{ title: string; count: number; tag?: string }>("replica-b");
    clientB.merge(clientA.exportDelta(0));

    // Offline divergence
    clientA.set("title", "Edited by A");
    clientA.set("tag", "fast");
    clientB.set("count", 42);
    clientB.set("title", "Edited by B"); // same clock=3 as clientA's tag, or clock=3 vs A's clock=2

    // Exchange deltas in opposite orders
    const deltaA = clientA.exportDelta(0);
    const deltaB = clientB.exportDelta(0);
    clientA.merge(deltaB);
    clientB.merge(deltaA);

    expect(clientA.snapshot()).toEqual(clientB.snapshot());
    expect(clientA.get("count")).toBe(42);
    expect(clientA.get("tag")).toBe("fast");
  });

  test("treActionFetch throws typed TreHttpError on RFC 9457 problem+json", async () => {
    const mockFetch = (async () =>
      new Response(
        JSON.stringify({
          status: 422,
          code: "TRE-Q0302",
          title: "Action Validation Failed",
          detail: "note cannot be empty",
          field_errors: { note: "required" },
        }),
        { status: 422, headers: { "content-type": "application/problem+json" } },
      )) as unknown as typeof fetch;

    let caught: unknown;
    try {
      await treActionFetch("/actions/note", { note: "" }, mockFetch);
    } catch (e) {
      caught = e;
    }
    expect(caught).toBeInstanceOf(TreHttpError);
    expect((caught as TreHttpError).problem.code).toBe("TRE-Q0302");
    expect((caught as TreHttpError).problem.field_errors?.note).toBe("required");
  });
});

describe("@tre/core real wasm$ QRL, View Transitions & @tre/dev-bridge", () => {
  test("retries a failed WASM fetch and shares the successful lazy load", async () => {
    const wasmPath = new URL("../../../examples/wasm-qrl/compute.wasm", import.meta.url).pathname;
    const wasmBytes = await Bun.file(wasmPath).arrayBuffer();

    const doc: MinimalDocument = {
      addEventListener: () => {},
      querySelector: () => null,
      querySelectorAll: () => [],
    };
    const kernel = bootResumableKernel(doc, async () => () => {});
    expect(kernel.getLoadedQrlCount()).toBe(0);

    let requests = 0;
    const mockFetch = (async () => {
      requests++;
      if (requests === 1) return new Response(null, { status: 503 });
      return new Response(wasmBytes, { status: 200, headers: { "content-type": "application/wasm" } });
    }) as unknown as typeof fetch;

    const path = "/_tre/compute.wasm";
    await expect(kernel.loadWasmQrl(path, mockFetch)).rejects.toThrow("503");
    expect(kernel.getLoadedQrlCount()).toBe(0);
    const retry = kernel.loadWasmQrl(path, mockFetch);
    expect(kernel.loadWasmQrl(path, mockFetch)).toBe(retry);
    const exports = await retry;
    const fib = exports.fib as (n: number) => number;
    const checksum = exports.checksum as (a: number, b: number) => number;
    expect(fib(10)).toBe(55);
    expect(checksum(7, 3)).toBe(220);
    expect(kernel.getLoadedQrlIds()).toContain(path);
    expect(requests).toBe(2);
  });

  test("navigateWithViewTransition invokes startViewTransition and @tre/dev-bridge reports 0ms hydration", async () => {
    let transitioned = false;
    let swapped = false;
    await navigateWithViewTransition(
      () => {
        swapped = true;
      },
      {
        startViewTransition(cb) {
          transitioned = true;
          return { finished: Promise.resolve(cb()).then(() => undefined) };
        },
      },
    );
    expect(transitioned).toBe(true);
    expect(swapped).toBe(true);

    const report = collectBrowserInspectSnapshot(
      "http://127.0.0.1/",
      [
        { getAttribute: (n) => (n === "tre:container" ? "c1" : null) },
        { getAttribute: (n) => (n === "tre:container" ? "c2" : null) },
      ],
      [{ textContent: "VFJFUw" }],
      new Set(["c1"]),
      ["c_abc"],
      0,
    );
    expect(report.containersTotal).toBe(2);
    expect(report.containersResumed).toBe(1);
    expect(report.hydrationMs).toBe(0);
    expect(report.totalSnapshotBytes).toBe(6);
  });

  test("patches reactive [tre:a] attributes alongside [tre:t] text on signal updates", async () => {
    const snapB64 = bytesToBase64url(encodeSnapshot(new Map([[0, false]])));
    const attrs = new Map<string, string>([["tre:a", "0:disabled"]]);
    const button: MinimalElement = {
      textContent: null,
      parentElement: null,
      getAttribute: (n) => (n === "tre:on" ? "click:c_toggle#0" : attrs.get(n) ?? null),
      setAttribute: (n, v) => {
        attrs.set(n, v);
      },
      removeAttribute: (n) => {
        attrs.delete(n);
      },
    };
    const container: MinimalElement = {
      textContent: null,
      parentElement: null,
      getAttribute: (n) => (n === "tre:container" ? "root" : null),
    };
    button.parentElement = container;
    const scriptEl: MinimalElement = {
      textContent: snapB64,
      parentElement: container,
      getAttribute: (n) => (n === "tre:c" ? "root" : null),
    };
    container.querySelectorAll = (sel) => {
      if (sel === 'script[type="tre/bin"]') return [scriptEl];
      if (sel.includes("tre\\:a")) return [button];
      return [];
    };
    const doc: MinimalDocument = {
      addEventListener: () => {},
      querySelector: () => null,
      querySelectorAll: () => [],
    };
    const kernel = bootResumableKernel(doc, async () => () => {
      const [disabled] = useLexicalScope<[Signal<boolean>]>();
      disabled.value = !disabled.value;
    });

    await kernel.dispatchElementEvent("click", button);
    expect(attrs.get("disabled")).toBe("");
    await kernel.dispatchElementEvent("click", button);
    expect(attrs.has("disabled")).toBe(false);
  });
});
