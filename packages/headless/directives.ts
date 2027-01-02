/**
 * Tre v0.5.0 Micro-Directives (< 1 KB gzipped, progressive enhancement).
 * - tre:debounce="250"   : debounced form.requestSubmit() on input
 * - tre:shortcut="mod+k" : keyboard shortcut to click element or open <dialog>
 * - tre:copy="#id"       : copy target element text to clipboard
 * - tre:optimistic       : immediately mark [data-tre-pending] on submit/click
 */

export function parseShortcut(spec: string): { mod: boolean; shift: boolean; alt: boolean; key: string } {
  const parts = spec.toLowerCase().split("+").map((p) => p.trim()).filter(Boolean);
  const key = parts[parts.length - 1] ?? "";
  return {
    mod: parts.includes("mod") || parts.includes("ctrl") || parts.includes("meta"),
    shift: parts.includes("shift"),
    alt: parts.includes("alt"),
    key,
  };
}

export function matchesShortcut(
  spec: string,
  event: { key: string; metaKey: boolean; ctrlKey: boolean; shiftKey: boolean; altKey: boolean },
): boolean {
  const parsed = parseShortcut(spec);
  if (!parsed.key || event.key.toLowerCase() !== parsed.key) return false;
  if (parsed.mod !== (event.metaKey || event.ctrlKey)) return false;
  if (parsed.shift !== event.shiftKey) return false;
  if (parsed.alt !== event.altKey) return false;
  return true;
}

export function attachTreDirectives(root: Document = document): () => void {
  const timers = new WeakMap<Element, ReturnType<typeof setTimeout>>();

  const onInput = (event: Event) => {
    const el = event.target;
    if (!(el instanceof HTMLElement)) return;
    const raw = el.getAttribute("tre:debounce");
    if (!raw) return;
    const ms = Math.max(50, Math.min(2000, Number(raw) || 250));
    const prev = timers.get(el);
    if (prev) clearTimeout(prev);
    timers.set(
      el,
      setTimeout(() => {
        const form = el.closest("form");
        if (form) form.requestSubmit();
      }, ms),
    );
  };

  const onClick = async (event: Event) => {
    const target = event.target instanceof Element ? event.target.closest("[tre\\:copy], [tre\\:optimistic]") : null;
    if (!(target instanceof HTMLElement)) return;

    if (target.hasAttribute("tre:optimistic")) {
      target.setAttribute("data-tre-pending", "true");
    }

    const copySelector = target.getAttribute("tre:copy");
    if (copySelector && navigator.clipboard) {
      const source = root.querySelector(copySelector);
      const text = source?.textContent?.trim();
      if (text) {
        try {
          await navigator.clipboard.writeText(text);
          target.setAttribute("data-copied", "true");
          setTimeout(() => target.removeAttribute("data-copied"), 1500);
        } catch {
          // Ignore clipboard permission errors silently
        }
      }
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const nodes = root.querySelectorAll<HTMLElement>("[tre\\:shortcut]");
    for (const node of nodes) {
      const spec = node.getAttribute("tre:shortcut");
      if (!spec || !matchesShortcut(spec, event)) continue;
      event.preventDefault();
      if (node instanceof HTMLDialogElement) {
        node.open ? node.close() : node.showModal();
      } else {
        node.click();
      }
      break;
    }
  };

  root.addEventListener("input", onInput);
  root.addEventListener("click", onClick);
  root.addEventListener("keydown", onKeyDown);

  return () => {
    root.removeEventListener("input", onInput);
    root.removeEventListener("click", onClick);
    root.removeEventListener("keydown", onKeyDown);
  };
}
