const HOST = "[data-tre-mode][data-tre-module]";
const scheduled = new WeakSet<Element>();

const importIsland: ModuleImporter = async (specifier) => {
  const url = new URL(specifier, document.baseURI);
  if (url.origin !== location.origin || !["http:", "https:"].includes(url.protocol)) {
    throw new TypeError("Tre island module must use a same-origin HTTP(S) URL");
  }
  return import(url.href);
};

function mountWithin(root: Document | Element) {
  const hosts = Array.from(root.querySelectorAll(HOST));
  if (root instanceof Element && root.matches(HOST)) hosts.unshift(root);
  const fresh = hosts.filter((host) => {
    if (scheduled.has(host)) return false;
    scheduled.add(host);
    return true;
  });
  bootIslands(fresh, importIsland);
}

mountWithin(document);
new MutationObserver((entries) => {
  for (const entry of entries) {
    for (const node of entry.addedNodes) {
      if (node instanceof Element && node.isConnected) mountWithin(node);
    }
  }
}).observe(document.body, { childList: true, subtree: true });
