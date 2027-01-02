const kind = "[data-tre-headless]";
const menu = '[data-tre-headless="popover"]';
const toast = '[data-tre-headless="toast"]';

function menuItems(el: Element): HTMLElement[] {
  return [...el.querySelectorAll<HTMLElement>("button:not(:disabled), a[href]")]
    .filter(item => item.getClientRects().length);
}

function rove(items: HTMLElement[], next: HTMLElement): void {
  for (const item of items) item.tabIndex = item === next ? 0 : -1;
}

document.addEventListener("toggle", event => {
  const el = event.target as HTMLElement;
  const state = (event as ToggleEvent).newState;
  if (el.matches(kind)) el.dataset.state = state;
  if (state === "open" && el.matches(menu)) {
    const items = menuItems(el);
    const active = items.find(item => item === document.activeElement);
    const current = active ?? items.find(item => item.tabIndex === 0) ?? items[0];
    if (current) rove(items, current);
  }
}, true);

document.addEventListener("close", event => {
  const dialog = event.target as HTMLDialogElement;
  if (dialog.matches(kind)) dialog.dataset.state = "closed";
}, true);

document.addEventListener("click", event => {
  const target = event.target as Element;
  const confirm = target.closest<HTMLAnchorElement>('[data-tre-headless="confirm"]');
  if (confirm && !event.defaultPrevented && !event.button &&
      !(event.metaKey || event.altKey || event.ctrlKey || event.shiftKey) && !confirm.target) {
    const dialog = document.getElementById(confirm.dataset.treDialog ?? "");
    if (dialog instanceof HTMLDialogElement && !dialog.open) {
      dialog.showModal();
      dialog.dataset.state = "open";
      event.preventDefault();
    }
  }
  if (target instanceof HTMLDialogElement && target.matches(kind)) {
    const { left, top, right, bottom } = target.getBoundingClientRect();
    if (event.clientX < left || event.clientX > right || event.clientY < top || event.clientY > bottom) target.close();
  }
  const notice = target.closest("[data-tre-dismiss]")?.closest<HTMLElement>(toast);
  if (notice) dismiss(notice);
});

let query = "";
let lastKey = 0;
document.addEventListener("keydown", event => {
  const target = event.target as HTMLElement;
  const parent = target.closest<HTMLElement>(menu);
  if (!parent || event.altKey || event.ctrlKey || event.metaKey ||
      target.matches("input, textarea, select, [contenteditable]")) return;
  const items = menuItems(parent);
  const index = items.indexOf(target);
  const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
  let next: HTMLElement | undefined;
  if (step) next = items[(index + step + items.length) % items.length];
  else if (event.key === "Home") next = items[0];
  else if (event.key === "End") next = items.at(-1);
  else if (event.key.length === 1 && event.key !== " ") {
    const now = Date.now();
    query = (now - lastKey > 500 ? "" : query) + event.key.toLowerCase();
    lastKey = now;
    next = items.find(el => el.textContent?.trim().toLowerCase().startsWith(query));
  }
  if (next) {
    event.preventDefault();
    rove(items, next);
    next.focus();
  }
});

function dismiss(el: HTMLElement): void {
  el.dataset.state = "closed";
  el.hidden = true;
}

function notices(root: ParentNode): void {
  for (const el of root.querySelectorAll<HTMLElement>(toast)) {
    const close = el.querySelector<HTMLElement>("[data-tre-dismiss]");
    if (el.hidden || !close?.hidden) continue;
    close.hidden = false;
    const ms = Number(el.dataset.treDuration);
    if (ms > 0) setTimeout(() => {
      if (!el.matches(":hover, :focus-within")) dismiss(el);
    }, Math.max(5000, ms));
  }
}
notices(document);
new MutationObserver(() => notices(document)).observe(document.body, { childList: true, subtree: true });
