(() => {
  const root = document.documentElement;
  const theme = document.querySelector(".theme");
  function applyTheme(light) {
    root.dataset.theme = light ? "light" : "dark";
    theme.setAttribute("aria-pressed", String(light));
    document.querySelector('meta[name="theme-color"]').content = light
      ? "#fafcfb"
      : "#06090a";
  }
  applyTheme(root.dataset.theme === "light");
  theme.hidden = false;
  theme.addEventListener("click", () => {
    applyTheme(root.dataset.theme !== "light");
    try {
      localStorage.setItem("tre-theme", root.dataset.theme);
    } catch {}
  });

  const menu = document.querySelector(".nav-menu");
  document.addEventListener("click", (e) => {
    if (!menu.contains(e.target) || e.target.closest("a")) menu.open = false;
  });
  document.addEventListener("keydown", (e) => {
    if (menu.open && e.key === "Escape") {
      menu.open = false;
      menu.querySelector("summary").focus();
    }
  });

  const clipboardIcon =
    '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><rect x="8" y="8" height="13" width="13" rx="2"/><path d="M15 5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2"/></svg>';
  function enableCopy(button, code, status) {
    let timer;
    button.hidden = false;
    button.addEventListener("click", async () => {
      clearTimeout(timer);
      try {
        await navigator.clipboard.writeText(code.textContent.trim());
        status.textContent = "Copied";
        button.innerHTML =
          '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="m4 12 5 5L20 6"/></svg>';
      } catch {
        const range = document.createRange();
        range.selectNodeContents(code);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
        status.textContent = "Selected. Use Copy.";
      }
      timer = setTimeout(() => {
        button.innerHTML = clipboardIcon;
        status.textContent = "";
      }, 2000);
    });
  }
  const terminal = document.querySelector(".terminal");
  if (terminal)
    enableCopy(
      terminal.querySelector("button"),
      terminal.querySelector("code"),
      terminal.querySelector("[role=status]"),
    );
  document.querySelectorAll(".panel .bar-head").forEach((bar) => {
    const code = bar.nextElementSibling?.querySelector("code");
    if (!code || bar.nextElementSibling.tagName !== "PRE") return;
    const status = document.createElement("span");
    status.setAttribute("role", "status");
    const copy = document.createElement("button");
    copy.className = "icon";
    copy.type = "button";
    copy.setAttribute(
      "aria-label",
      "Copy " + bar.querySelector("strong").textContent,
    );
    copy.innerHTML = clipboardIcon;
    bar.append(status, copy);
    enableCopy(copy, code, status);
  });

  if (!("commandForElement" in HTMLButtonElement.prototype)) {
    document.querySelectorAll("[commandfor]").forEach(
      (b) =>
        (b.onclick = () => {
          const dialog = document.getElementById(b.getAttribute("commandfor"));
          if (b.getAttribute("command") === "close") dialog.close();
          else dialog.showModal();
        }),
    );
  }
  const tabs = [...document.querySelectorAll("[data-wb-tab]")];
  if (!tabs.length) return;
  function select(current) {
    for (const tab of tabs) {
      tab.setAttribute("aria-selected", String(tab === current));
      tab.tabIndex = tab === current ? 0 : -1;
      document.getElementById(tab.getAttribute("aria-controls")).hidden =
        tab !== current;
    }
  }
  document.querySelector(".workbench").classList.add("enhanced");
  function syncTab() {
    const target = tabs.find(
      (tab) => "#" + tab.getAttribute("aria-controls") === location.hash,
    );
    if (target) {
      select(target);
      document.querySelector("#workbench").scrollIntoView();
    }
  }
  select(tabs[0]);
  syncTab();
  window.addEventListener("hashchange", syncTab);
  document
    .querySelector('.pitch a[href="#panel-islands"]')
    .addEventListener("click", (e) => {
      if (!e.ctrlKey && !e.metaKey && !e.shiftKey) {
        e.preventDefault();
        select(document.querySelector("#tab-islands"));
        document.querySelector("#workbench").scrollIntoView();
        document.querySelector("#tab-islands").focus({ preventScroll: true });
      }
    });
  tabs.forEach((tab, i) => {
    tab.onclick = () => select(tab);
    tab.onkeydown = (event) => {
      const next = {
        ArrowRight: (i + 1) % tabs.length,
        ArrowLeft: (i + tabs.length - 1) % tabs.length,
        Home: 0,
        End: tabs.length - 1,
      }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      select(tabs[next]);
      tabs[next].focus();
    };
  });

  const video = document.querySelector("video");
  document
    .querySelector('a[href="#demo"]')
    .addEventListener("click", (event) => {
      if (!event.metaKey && !event.ctrlKey && !event.shiftKey) {
        video.currentTime = 0;
        video.play().catch(() => video.focus({ preventScroll: true }));
      }
    });
})();
