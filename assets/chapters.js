// Loaded by Tre's client:visible directive. The native media links work on their own.
export function mount(host) {
  const video = document.querySelector("#dots-video");
  const links = [...host.querySelectorAll("a[data-start]")];
  for (const link of links) {
    link.addEventListener("click", (event) => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey)
        return;
      event.preventDefault();
      video.currentTime = Number(link.dataset.start);
      video.play().catch(() => video.focus({ preventScroll: true }));
      const rect = video.getBoundingClientRect();
      if (rect.bottom > innerHeight || rect.top < 76)
        video.scrollIntoView({ block: "center" });
    });
  }
  video.addEventListener("timeupdate", () => {
    const current = links
      .filter((link) => Number(link.dataset.start) <= video.currentTime)
      .pop();
    for (const link of links) {
      if (link === current) link.setAttribute("aria-current", "time");
      else link.removeAttribute("aria-current");
    }
  });
}
