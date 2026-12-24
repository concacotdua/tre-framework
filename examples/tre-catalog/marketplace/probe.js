import { autoBootTre } from "./kernel.js";

const kernel = autoBootTre();
const mode = new URLSearchParams(location.search).get("mode");
window.marketplaceReady = (async () => {
  if (mode === "eager" || mode === "primary") {
    const containers = mode === "eager" ? document.querySelectorAll("[tre\\:container]") : [];
    const actions = mode === "eager" ? document.querySelectorAll("[tre\\:on]")
      : [document.querySelector('button[data-action="compare"]')];
    const ids = new Set();
    for (const element of actions) {
      for (const binding of element.getAttribute("tre:on").split(";")) {
        const qrl = binding.split(":")[1]?.split("#")[0];
        if (qrl) ids.add(qrl);
      }
    }
    await kernel.prepare(containers, ids);
  }
  return {
    handlers: kernel.getLoadedQrlCount(),
    containers: kernel.getResumedContainers().length,
    readyMs: performance.now(),
  };
})();
window.marketplaceState = () => ({
  handlers: kernel.getLoadedQrlCount(),
  containers: kernel.getResumedContainers().length,
});
