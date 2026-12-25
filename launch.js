const command = document.querySelector("#install-command");
const copy = document.querySelector("#copy-install");
const status = document.querySelector("#copy-status");
const installer = document.querySelector("a[download][href='./install-tre.sh']");

if (command && copy && status && installer && /^https?:$/.test(location.protocol)) {
  command.textContent = `curl -fsSLO '${installer.href}' && sh ./install-tre.sh`;

  if (navigator.clipboard) {
    copy.hidden = false;
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(command.textContent);
        copy.textContent = "Copied";
        status.textContent = "Install command copied.";
      } catch {
        const selection = window.getSelection();
        const range = document.createRange();
        range.selectNodeContents(command);
        selection.removeAllRanges();
        selection.addRange(range);
        status.textContent = "The command is selected. Use your keyboard to copy it.";
      }
    });
  }
}
