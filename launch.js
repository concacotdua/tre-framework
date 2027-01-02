(() => {
  const $ = (s) => document.querySelectorAll(s);
  const id = (x) => document.getElementById(x);

  // 1. Hero command switcher + clipboard copy
  const cmdBtns = [...$("[data-cmd-btn]")], cmdRows = [...$("[data-cmd-row]")];
  const copyBtn = id("copy-cmd"), statusEl = id("copy-status");
  cmdBtns.forEach((b) => b.addEventListener("click", () => {
    const k = b.dataset.cmdBtn;
    cmdBtns.forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
    cmdRows.forEach((r) => r.toggleAttribute("data-active", r.dataset.cmdRow === k));
  }));
  if (copyBtn) {
    let t = 0;
    copyBtn.addEventListener("click", async () => {
      const txt = (document.querySelector("[data-cmd-row][data-active] code") || cmdRows[0]?.querySelector("code"))?.textContent.trim();
      if (!txt) return;
      try {
        if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(txt);
        else {
          const ta = Object.assign(document.createElement("textarea"), { value: txt, readOnly: true });
          ta.style.cssText = "position:fixed;opacity:0";
          document.body.append(ta); ta.select(); document.execCommand("copy"); ta.remove();
        }
        copyBtn.textContent = "Copied";
        if (statusEl) statusEl.textContent = `Copied: ${txt}`;
      } catch { copyBtn.textContent = "Failed"; }
      clearTimeout(t); t = setTimeout(() => { copyBtn.textContent = "Copy"; }, 1800);
    });
  }

  // 2. Hybrid Architecture WAI-ARIA 4-tab workbench
  const tabs = [...$("[data-wb-tab]")], panels = [...$("[data-wb-panel]")];
  const showTab = (tab, focus) => {
    const k = tab.dataset.wbTab;
    tabs.forEach((x) => { const on = x === tab; x.setAttribute("aria-selected", String(on)); x.tabIndex = on ? 0 : -1; });
    panels.forEach((p) => { const on = p.dataset.wbPanel === k; p.hidden = !on; p.toggleAttribute("data-active", on); });
    if (focus) tab.focus();
  };
  if (tabs.length) {
    panels.forEach((p) => { p.hidden = !p.hasAttribute("data-active"); });
    tabs.forEach((tab, i) => {
      tab.addEventListener("click", () => showTab(tab, false));
      tab.addEventListener("keydown", (e) => {
        const last = tabs.length - 1;
        const m = { ArrowRight: i === last ? 0 : i + 1, ArrowLeft: i === 0 ? last : i - 1, Home: 0, End: last };
        if (e.key in m) { e.preventDefault(); showTab(tabs[m[e.key]], true); }
      });
    });
  }

  // 3. Progressive Lab JS ON / OFF simulator
  const jsBtn = id("js-toggle-btn"), jsDesc = id("js-mode-desc"), jsBadge = id("js-mode-badge");
  if (jsBtn && jsDesc && jsBadge) {
    jsBtn.addEventListener("click", () => {
      const on = jsBtn.getAttribute("aria-pressed") !== "true";
      jsBtn.setAttribute("aria-pressed", String(on));
      jsBtn.textContent = on ? "ON" : "OFF";
      jsBadge.textContent = on ? "JS: ON · Enhanced" : "JS: OFF · Pure Native HTTP";
      jsDesc.innerHTML = on
        ? "With <strong>JavaScript ON</strong>, Tre enhances navigation, live regions, and opt-in islands smoothly while keeping native HTTP semantics underneath."
        : "With <strong>JavaScript OFF</strong>, every route, search URL, <code>422</code> draft recovery, <code>303</code> redirect, and <code>206</code> media stream works 100% natively via Gióng.";
    });
  }

  // 4. Close native <details class="nav-menu"> on Escape or outside click
  const menu = document.querySelector(".nav-menu");
  if (menu) {
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && menu.open) { menu.open = false; menu.querySelector("summary")?.focus(); } });
    document.addEventListener("click", (e) => { if (menu.open && !menu.contains(e.target)) menu.open = false; });
  }
})();
