const selector = "[data-tre-live-region]";
const streams = new Map<Element, EventSource>();

function sync() {
  for (const [el, source] of streams) {
    if (el.isConnected) continue;
    source.close();
    streams.delete(el);
  }
  for (const el of document.querySelectorAll<HTMLElement>(selector)) {
    if (streams.has(el) || !el.id) continue;
    const script = document.querySelector<HTMLScriptElement>("script[data-tre-live-runtime]");
    if (!script) continue;
    const base = new URL(script.src);
    base.pathname = base.pathname.split("/_tre/")[0] + "/_tre/live-region";
    base.search = new URLSearchParams({ id: el.id, topic: el.dataset.treLiveRegion ?? "" }).toString();
    const source = new EventSource(base);
    source.addEventListener("tre-region", event => {
      if (!el.isConnected) return;
      try {
        const html: unknown = JSON.parse(event.data);
        if (typeof html === "string" && el.innerHTML !== html) el.innerHTML = html;
      } catch { /* Keep the last complete server render. */ }
    });
    streams.set(el, source);
  }
}

sync();
const observer = new MutationObserver(records => {
  if (records.some(record => {
    const nodes = [...record.addedNodes, ...record.removedNodes];
    return nodes.some(node => node instanceof Element && (node.matches(selector) || node.querySelector(selector)));
  })) sync();
});
observer.observe(document.body, { childList: true, subtree: true });
