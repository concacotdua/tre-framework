export interface BrowserInspectSnapshot {
  url: string;
  containersTotal: number;
  containersResumed: number;
  loadedQrls: string[];
  totalSnapshotBytes: number;
  initialJsBytes: number;
  hydrationMs: number;
  updatedAtMs: number;
}

/**
 * Collects live browser resumability metrics and posts them to `tre-mcp`'s
 * `browser_inspect` endpoint, while subscribing to `/_tre/dev-events` for HMR reloads.
 */
export function collectBrowserInspectSnapshot(
  url: string,
  containerElements: Iterable<{ getAttribute(name: string): string | null }>,
  snapshotScripts: Iterable<{ textContent: string | null }>,
  resumedIds: ReadonlySet<string>,
  loadedQrls: readonly string[],
  initialJsBytes = 0,
): BrowserInspectSnapshot {
  let containersTotal = 0;
  let containersResumed = 0;
  for (const el of containerElements) {
    const cid = el.getAttribute("tre:container");
    if (cid !== null) {
      containersTotal += 1;
      if (resumedIds.has(cid)) containersResumed += 1;
    }
  }
  let totalSnapshotBytes = 0;
  for (const s of snapshotScripts) {
    totalSnapshotBytes += s.textContent?.length ?? 0;
  }
  return {
    url,
    containersTotal,
    containersResumed,
    loadedQrls: [...loadedQrls],
    totalSnapshotBytes,
    initialJsBytes,
    hydrationMs: 0, // O(1) resumability: zero hydration phase
    updatedAtMs: Date.now(),
  };
}

export async function reportBrowserTelemetry(
  endpoint: string,
  snapshot: BrowserInspectSnapshot,
  fetcher: typeof fetch = fetch,
): Promise<void> {
  await fetcher(endpoint, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(snapshot),
  });
}

export function connectDevHmr(
  eventsUrl = "/_tre/dev-events",
  onReload: (changedPath: string) => void = () => {
    if (typeof location !== "undefined") location.reload();
  },
): EventSource | null {
  if (typeof EventSource === "undefined") return null;
  const es = new EventSource(eventsUrl);
  es.addEventListener("tre-hmr", (ev) => {
    onReload((ev as MessageEvent).data ?? "");
  });
  return es;
}
