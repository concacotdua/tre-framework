(() => {
  // 1. Copy install command
  const copyBtn = document.getElementById("copy-install");
  const cmdEl = document.getElementById("install-command");
  const statusEl = document.getElementById("copy-status");
  if (copyBtn && cmdEl && navigator.clipboard) {
    copyBtn.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(cmdEl.textContent.trim());
        copyBtn.textContent = "Copied";
        if (statusEl) statusEl.textContent = "Install command copied to clipboard.";
        setTimeout(() => { copyBtn.textContent = "Copy"; }, 1800);
      } catch {
        copyBtn.textContent = "Failed";
      }
    });
  }

  // 2. Hero 3-Tab Workbench
  const tabs = document.querySelectorAll(".wb-bar [role='tab']");
  const panels = document.querySelectorAll(".wb-panel");
  tabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const target = tab.dataset.tab;
      tabs.forEach((t) => t.setAttribute("aria-selected", String(t === tab)));
      panels.forEach((p) => { p.hidden = p.dataset.panel !== target; });
    });
  });

  // 3. Interactive JS ON / OFF Lab Simulator
  const jsBtn = document.getElementById("js-toggle-btn");
  const jsDesc = document.getElementById("js-mode-desc");
  const jsBadge = document.getElementById("js-mode-badge");
  if (jsBtn && jsDesc && jsBadge) {
    jsBtn.addEventListener("click", () => {
      const isOn = jsBtn.getAttribute("aria-pressed") === "true";
      const next = !isOn;
      jsBtn.setAttribute("aria-pressed", String(next));
      jsBtn.textContent = next ? "ON" : "OFF";
      jsBadge.textContent = next ? "JS: ON · Enhanced" : "JS: OFF · Pure Native HTTP";
      jsDesc.innerHTML = next
        ? "With <strong>JavaScript ON</strong>, Tre enhances navigation and form submissions smoothly while preserving native HTTP semantics underneath."
        : "With <strong>JavaScript OFF</strong>, every route, search URL, <code>422</code> draft recovery, and <code>303</code> redirect still works 100% natively via Gióng.";
    });
  }
})();
