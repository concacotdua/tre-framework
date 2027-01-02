import { LiveSignalRegistry } from "../../live/src/index.ts";

const ROOT = "[tre\\:container]";
const RELEASE = 'meta[name="tre-release"]';
const PARTIAL = { "x-tre-partial": "1" };
const REGION = "[data-tre-region][data-tre-key][data-tre-revision]";
const REGION_TYPE = "application/vnd.tre.region+html";
const REGION_SET_TYPE = "application/vnd.tre.regions+html";
const REGION_SCOPE = "[data-tre-region-scope]";
const REGION_LIST = "[data-tre-region-list]";
const REGION_NUMBER = /^\d+$/;
const LIST_KEY = /^(0|[1-9]\d*)$/;
const REQUEST_TIMEOUT = 15_000;
const UNCONFIRMED = "We could not confirm this submission. Check whether it was saved before trying again.";
const pendingForms = new WeakSet<HTMLFormElement>();
const booted = new WeakSet<Document>();
let stopLive: (() => void) | undefined;
let navigation: AbortController | undefined;
let intent = 0;
let renderedUrl = "";

function nextIntent(): number {
  intent++;
  navigation?.abort();
  navigation = undefined;
  return intent;
}

function resolveUrl(raw: string, base: string): URL | undefined {
  try {
    const url = new URL(raw, base);
    if ((url.protocol === "http:" || url.protocol === "https:") && url.origin === location.origin) {
      return url;
    }
  } catch { /* Let the browser handle invalid URLs. */ }
}

function sameWindow(target: string | null): boolean {
  const effective = target || document.querySelector("base[target]")?.getAttribute("target");
  return !effective || effective.toLowerCase() === "_self";
}

function contentType(res: Response): string {
  return (res.headers.get("content-type") ?? "").split(";")[0].trim().toLowerCase();
}

function formNotice(form: HTMLFormElement, message: string, role = "alert"): void {
  let notice = form.querySelector("[data-tre-form-notice]");
  if (!notice) {
    notice = document.createElement("p");
    notice.setAttribute("data-tre-form-notice", "");
    form.prepend(notice);
  }
  notice.setAttribute("role", role);
  notice.textContent = message;
}

async function swapHtml(
  res: Response,
  url: URL | undefined,
  isCurrent: () => boolean,
): Promise<boolean> {
  if (!isCurrent() || contentType(res) !== "text/html") return false;
  const body = await res.text();
  if (!isCurrent()) return false;
  const nextDoc = new DOMParser().parseFromString(body, "text/html");
  const release = document.querySelector(RELEASE)?.getAttribute("content");
  const nextRoot = nextDoc.querySelector(ROOT);
  const curRoot = document.querySelector(ROOT);
  if (!release || release !== nextDoc.querySelector(RELEASE)?.getAttribute("content") || !nextRoot || !curRoot) {
    return false;
  }
  for (const runtime of ["script[data-tre-headless-runtime]", "script[data-tre-live-runtime]", "script[data-tre-island-runtime]"]) {
    if (document.querySelector(runtime)?.getAttribute("src") !== nextDoc.querySelector(runtime)?.getAttribute("src")) {
      return false;
    }
  }
  const currentStyles = [...document.head.querySelectorAll("link[data-tre-style], style[data-tre-style]")];
  const nextStyles = [...nextDoc.head.querySelectorAll("link[data-tre-style], style[data-tre-style]")];
  const inline = (element: Element) => element.tagName === "STYLE";
  const sameStyles = currentStyles.length === nextStyles.length && nextStyles.every((style, index) => {
    const previous = currentStyles[index];
    return style.tagName === previous.tagName && (inline(style)
      ? style.getAttribute("data-tre-style") === previous.getAttribute("data-tre-style") && style.textContent === previous.textContent
      : style.getAttribute("href") === previous.getAttribute("href"));
  });
  // A full-document navigation receives its own CSP. Never insert new
  // inline CSS under the old document's policy; unchanged shared styles
  // can be reused. POST redirects fall back to GET, never replay the POST.
  if (!sameStyles && [...currentStyles, ...nextStyles].some(inline)) return false;
  const invalidDialog = res.status === 422
    ? curRoot.querySelector<HTMLDialogElement>("dialog[open][data-tre-headless]")?.id
    : undefined;
  const apply = () => {
    if (!isCurrent()) return;
    if (url && url.href !== location.href) history.pushState(null, "", url.href);
    renderedUrl = location.pathname + location.search;
    document.title = nextDoc.title;
    if (!sameStyles) {
      for (const link of currentStyles) link.remove();
      document.head.append(...nextStyles);
    }
    const nextRegistry = nextDoc.getElementById("tre-qrl-registry");
    const registry = document.getElementById("tre-qrl-registry");
    if (nextRegistry && registry) registry.textContent = nextRegistry.textContent;
    else if (nextRegistry) document.head.append(nextRegistry);
    else registry?.remove();
    curRoot.replaceWith(nextRoot);
    if (invalidDialog) {
      const dialog = document.getElementById(invalidDialog);
      if (dialog instanceof HTMLDialogElement && !dialog.open) {
        dialog.showModal();
        dialog.dataset.state = "open";
      }
    }
    if (url) {
      const focus = nextRoot.querySelector<HTMLElement>("main, h1") ?? (nextRoot as HTMLElement);
      if (!focus.hasAttribute("tabindex")) focus.setAttribute("tabindex", "-1");
      focus.focus({ preventScroll: true });
      window.scrollTo(0, 0);
    }
    bootLive(document);
  };
  if (typeof document.startViewTransition === "function" &&
      !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
    // The animation can be skipped while its DOM callback still succeeds.
    let transition: ViewTransition | undefined;
    try { transition = document.startViewTransition(apply); }
    catch { apply(); }
    if (transition) await (transition.updateCallbackDone ?? transition.finished);
  } else {
    apply();
  }
  return true;
}

async function swapRegions(
  res: Response,
  current: Element,
  scope: Element | null,
  multiple: boolean,
  isCurrent: () => boolean,
): Promise<boolean> {
  const body = await res.text();
  if (!isCurrent()) return false;
  const fragment = document.createElement("template");
  fragment.innerHTML = body;
  const incoming = [...fragment.content.children];
  if (multiple ? !scope || incoming.length < 2 : incoming.length !== 1) return false;
  const available = scope
    ? [...scope.querySelectorAll(REGION)].filter((region) => region.closest(REGION_SCOPE) === scope)
    : [current];
  const targets = new Set<Element>();
  const identities = new Set<string>();
  const changes: Array<() => void> = [];
  const primaryName = current.getAttribute("data-tre-region");
  const primaryKey = current.getAttribute("data-tre-key");
  let foundPrimary = false;
  for (const next of incoming) {
    if (!next.matches(REGION)) return false;
    const name = next.getAttribute("data-tre-region")!;
    const key = next.getAttribute("data-tre-key")!;
    const revision = next.getAttribute("data-tre-revision") ?? "";
    const inserted = next.hasAttribute("data-tre-insert");
    const removed = next.hasAttribute("data-tre-remove");
    if (!REGION_NUMBER.test(revision)) return false;
    if (removed && (!(next instanceof HTMLTemplateElement) || next.content.hasChildNodes())) return false;
    if (inserted && next instanceof HTMLTemplateElement) return false;
    const identity = JSON.stringify([name, key]);
    if (identities.has(identity)) return false;
    identities.add(identity);
    const matches = available.filter((region) =>
      region.getAttribute("data-tre-region") === name && region.getAttribute("data-tre-key") === key);
    if (matches.length > 1) return false;
    const [target] = matches;
    if (inserted) {
      if (!scope || !LIST_KEY.test(key)) return false;
      const lists = [...scope.querySelectorAll(REGION_LIST)].filter((list) =>
        list.getAttribute("data-tre-region-list") === name && list.closest(REGION_SCOPE) === scope);
      const [list] = lists;
      if (lists.length !== 1 || list.closest(REGION) || (target && target.parentElement !== list)) return false;
      next.removeAttribute("data-tre-insert");
      if (!target) {
        const siblings = [...list.children].filter((child) =>
          child.matches(REGION) && child.getAttribute("data-tre-region") === name);
        if (siblings.some((child) => !LIST_KEY.test(child.getAttribute("data-tre-key") ?? ""))) return false;
        changes.push(() => {
          // Read the position at apply time because another region in the patch
          // may already have replaced a sibling.
          const after = [...list.children].find((child) =>
            child.matches(REGION) && child.getAttribute("data-tre-region") === name &&
            BigInt(child.getAttribute("data-tre-key")!) > BigInt(key));
          list.insertBefore(next, after ?? null);
        });
        continue;
      }
    }
    if (!target) return false;
    if (name === primaryName && key === primaryKey) foundPrimary = true;
    if ([...targets].some((other) => target.contains(other) || other.contains(target))) return false;
    targets.add(target);
    const previous = target.getAttribute("data-tre-revision") ?? "";
    if (!REGION_NUMBER.test(previous)) return false;
    if (BigInt(revision) <= BigInt(previous)) continue;
    if (target.hasAttribute("data-tre-remove") && !inserted && !removed) return false;
    changes.push(() => {
      const restoreFocus = target.contains(document.activeElement);
      target.replaceWith(next);
      const focus = removed ? scope?.querySelector("h1") ?? scope : next;
      if (restoreFocus && focus instanceof HTMLElement) {
        focus.setAttribute("tabindex", "-1");
        focus.focus({ preventScroll: true });
      }
    });
  }
  if (!foundPrimary) return false;
  for (const change of changes) change();
  return true;
}

export async function handleNavClick(anchor: Element, ev: MouseEvent): Promise<void> {
  if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey ||
      !sameWindow(anchor.getAttribute("target")) || anchor.hasAttribute("download") || anchor.hasAttribute("ping")) {
    return;
  }
  const href = anchor.getAttribute("href");
  const url = href ? resolveUrl(href, anchor.baseURI) : undefined;
  if (!url || url.href.includes("#")) return;

  ev.preventDefault();
  const id = nextIntent();
  const isCurrent = () => id === intent;
  const controller = new AbortController();
  navigation = controller;
  const timer = setTimeout(() => controller.abort(), REQUEST_TIMEOUT);
  try {
    const res = await fetch(url, { headers: PARTIAL, signal: controller.signal, mode: "same-origin" });
    const finalUrl = resolveUrl(res.url || url.href, url.href);
    if (res.ok && finalUrl && await swapHtml(res, finalUrl, isCurrent)) return;
  } catch { /* A GET can fall back to a document navigation. */ }
  finally {
    clearTimeout(timer);
    if (navigation === controller) navigation = undefined;
  }
  if (isCurrent()) location.assign(url.href);
}

export async function handleEnhancedSubmit(form: HTMLFormElement, ev: SubmitEvent): Promise<void> {
  if (ev.defaultPrevented || form.hasAttribute("data-tre-native")) return;
  if (pendingForms.has(form)) {
    ev.preventDefault();
    return;
  }
  const submitter = ev.submitter;
  const method = (submitter?.getAttribute("formmethod") ?? form.getAttribute("method"))?.toLowerCase();
  const encoding = (submitter?.getAttribute("formenctype") ?? form.enctype).toLowerCase();
  const target = submitter?.getAttribute("formtarget") ?? form.getAttribute("target");
  const action = submitter?.getAttribute("formaction") ?? form.getAttribute("action");
  const url = resolveUrl(action || location.href, form.baseURI);
  if (method !== "post" || encoding !== "application/x-www-form-urlencoded" || !url || !sameWindow(target)) return;
  const body = new URLSearchParams();
  try {
    for (const [name, value] of new FormData(form, submitter)) {
      if (typeof value !== "string") return;
      body.append(name, value);
    }
  } catch { return; }

  ev.preventDefault();
  pendingForms.add(form);
  const previousBusy = form.getAttribute("aria-busy");
  form.setAttribute("aria-busy", "true");
  const pending = [form, submitter].flatMap(el => {
    if (!el?.setAttribute) return [];
    const previous = el.getAttribute("data-tre-pending");
    const state = el.getAttribute("data-state");
    el.setAttribute("data-tre-pending", "");
    el.setAttribute("data-state", "pending");
    return [{ el, previous, state }];
  });
  form.querySelector("[data-tre-form-notice]")?.remove();
  const region = form.closest(REGION);
  const regionScope = region?.closest(REGION_SCOPE) ?? null;
  const id = nextIntent();
  const isCurrent = () => region ? form.isConnected : id === intent;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), REQUEST_TIMEOUT);
  let redirect: URL | undefined;
  try {
    const res = await fetch(url, { method: "POST", body, headers: PARTIAL, signal: controller.signal, mode: "same-origin" });
    const mediaType = contentType(res);
    if (res.ok && region && (mediaType === REGION_TYPE || mediaType === REGION_SET_TYPE)) {
      const multiple = mediaType === REGION_SET_TYPE;
      const scope = multiple ? regionScope : null;
      const isPatchCurrent = scope ? () => scope.isConnected : isCurrent;
      if (isPatchCurrent() && await swapRegions(res, region, scope, multiple, isPatchCurrent)) return;
      if (isCurrent()) formNotice(form, "The update was saved. Reload the page to see the latest result.", "status");
      return;
    }
    if (!isCurrent()) return;
    redirect = res.redirected ? resolveUrl(res.url, url.href) : undefined;
    if ((res.ok || (res.status >= 400 && res.status < 500)) &&
        await swapHtml(res, redirect, isCurrent)) return;
    if (!isCurrent()) return;
    if (redirect) {
      location.assign(redirect.href);
    } else if (res.status === 204) {
      return;
    } else if (res.ok) {
      formNotice(form, "The server accepted the submission. Reload the page to check the result.", "status");
    } else if (res.status < 500 && contentType(res) === "application/problem+json") {
      const problem = await res.json().catch(() => null) as { detail?: unknown; title?: unknown } | null;
      if (isCurrent()) {
        const text = typeof problem?.detail === "string" ? problem.detail : problem?.title;
        formNotice(form, typeof text === "string" ? text : "The submission was rejected.");
      }
    } else if (res.status < 500) {
      formNotice(form, "The submission was rejected.");
    } else {
      formNotice(form, UNCONFIRMED);
    }
  } catch {
    if (isCurrent()) {
      if (redirect) location.assign(redirect.href);
      else formNotice(form, UNCONFIRMED);
    }
  } finally {
    clearTimeout(timer);
    pendingForms.delete(form);
    for (const { el, previous, state } of pending) {
      if (previous === null) el.removeAttribute("data-tre-pending");
      else el.setAttribute("data-tre-pending", previous);
      if (state === null) el.removeAttribute("data-state");
      else el.setAttribute("data-state", state);
    }
    if (previousBusy === null) form.removeAttribute("aria-busy");
    else form.setAttribute("aria-busy", previousBusy);
  }
}

/** Register only after this module is available, leaving earlier interactions to the browser. */
export function bootEnhancement(doc: Document): void {
  if (booted.has(doc)) return;
  booted.add(doc);
  renderedUrl = location.pathname + location.search;
  doc.addEventListener("click", (ev) => {
    const anchor = (ev.target as Element | null)?.closest?.("a[href][tre\\:nav]");
    if (anchor) void handleNavClick(anchor, ev);
  });
  doc.addEventListener("submit", (ev) => {
    const form = ev.target as HTMLFormElement | null;
    if (form?.matches?.("form[tre\\:enhance]")) void handleEnhancedSubmit(form, ev as SubmitEvent);
  });
  doc.defaultView?.addEventListener("popstate", () => {
    if (location.pathname + location.search === renderedUrl) return;
    nextIntent();
    location.reload();
  });
  bootLive(doc);
}

export function bootLive(doc: Document): void {
  stopLive?.();
  stopLive = undefined;
  if (typeof EventSource === "undefined") return;
  const nodes = new Map<string, Element[]>();
  for (const el of doc.querySelectorAll("[tre\\:live]")) {
    const topic = el.getAttribute("tre:live");
    if (!topic) continue;
    const existing = nodes.get(topic);
    if (existing) existing.push(el);
    else nodes.set(topic, [el]);
  }
  if (nodes.size === 0) return;
  const registry = new LiveSignalRegistry();
  for (const [topic, elements] of nodes) {
    registry.getOrCreate(topic, elements[0].textContent ?? "").subscribe((value) => {
      for (const el of elements) el.textContent = value === null ? "" : String(value);
    });
  }
  try { stopLive = registry.connect([...nodes.keys()]); }
  catch (error) { console.warn("Tre live updates unavailable", error); }
}
