/**
 * @tre/core — Hybrid Client Island & Opt-in SPA Zone Loader (< 1.5 KB).
 * Offloads heavy client interactions (data grids, charts, canvas, SPA zones)
 * to the browser CPU/RAM/WASM without forcing a monolithic JS runtime on static routes.
 */

export type HydrationMode = "load" | "visible" | "idle" | "spa";

export interface IslandElementLike {
  getAttribute(name: string): string | null;
  setAttribute(name: string, value: string): void;
}

export interface IslandModule {
  mount(el: IslandElementLike, props: Record<string, unknown>): void | Promise<void>;
}

export type ModuleImporter = (specifier: string) => Promise<IslandModule>;

const pendingMounts = new WeakSet<IslandElementLike>();

export function parseIslandProps(raw: string | null): Record<string, unknown> {
  if (!raw || !raw.trim()) return {};
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

/**
 * Mounts a single `<tre-island>` element using the provided importer.
 * Idempotent: skips elements already marked `data-tre-mounted="1"`.
 */
export async function mountIsland(
  el: IslandElementLike,
  importer: ModuleImporter = (spec) => import(/* @vite-ignore */ spec) as Promise<IslandModule>,
): Promise<boolean> {
  if (el.getAttribute("data-tre-mounted") === "1" || pendingMounts.has(el)) return false;
  const modPath = el.getAttribute("data-tre-module");
  if (!modPath) return false;

  pendingMounts.add(el);
  try {
    const mod = await importer(modPath);
    if (typeof mod.mount !== "function") throw new TypeError("Tre island module must export mount");
    await mod.mount(el, parseIslandProps(el.getAttribute("data-tre-props")));
    el.setAttribute("data-tre-mounted", "1");
    return true;
  } finally {
    pendingMounts.delete(el);
  }
}

/**
 * Schedules hydration for all `<tre-island>` hosts in a document according to their
 * `data-tre-mode` (`load`, `visible`, `idle`, `spa`).
 */
export function bootIslands(
  elements: Iterable<IslandElementLike>,
  importer: ModuleImporter = (spec) => import(/* @vite-ignore */ spec) as Promise<IslandModule>,
): { immediate: Promise<boolean>[]; deferredCount: number } {
  const immediate: Promise<boolean>[] = [];
  let deferredCount = 0;
  const mount = (el: IslandElementLike) => mountIsland(el, importer).catch((error) => {
    console.error("Tre island failed to mount", error);
    return false;
  });

  for (const el of elements) {
    const mode = (el.getAttribute("data-tre-mode") || "load") as HydrationMode;
    if (mode === "load" || mode === "spa") {
      immediate.push(mount(el));
    } else if (mode === "visible") {
      deferredCount++;
      if (typeof IntersectionObserver !== "undefined") {
        const io = new IntersectionObserver((entries) => {
          if (entries.some((e) => e.isIntersecting)) {
            io.disconnect();
            void mount(el);
          }
        });
        io.observe(el as unknown as Element);
      } else {
        immediate.push(mount(el));
      }
    } else if (mode === "idle") {
      deferredCount++;
      const ric = (globalThis as unknown as { requestIdleCallback?: (cb: () => void) => void }).requestIdleCallback;
      if (typeof ric === "function") {
        ric(() => void mount(el));
      } else {
        setTimeout(() => void mount(el), 1);
      }
    }
  }

  return { immediate, deferredCount };
}
