(() => {
  function applyPanels() {
    let applied = false;
    for (const ready of document.querySelectorAll("template[data-tre-panel-ready]")) {
      const slot = ready.getAttribute("data-tre-panel-ready");
      if (!/^\d+$/.test(slot)) continue;
      const placeholder = document.querySelector(`template[data-tre-defer="${slot}"]`);
      const panel = document.querySelector(`template[data-tre-panel="${slot}"]`);
      if (!placeholder || !panel) continue;
      document.querySelector(`[data-tre-fallback="${slot}"]`)?.remove();
      placeholder.replaceWith(panel.content);
      panel.remove();
      ready.remove();
      applied = true;
    }
    if (applied && !document.querySelector("template[data-tre-defer]")) {
      document.querySelector("[data-tre-stream-fallback]")?.remove();
    }
  }

  // An async script can also start after the final panel has arrived.
  applyPanels();
  if (document.readyState === "loading") {
    const observer = new MutationObserver(applyPanels);
    observer.observe(document.documentElement, { childList: true, subtree: true });
    document.addEventListener("DOMContentLoaded", () => {
      observer.disconnect();
      applyPanels();
    }, { once: true });
  }
})();
