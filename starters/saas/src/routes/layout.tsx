import { AppShell } from "@tre/ui";

export default function SaasLayout() {
  return (
    <AppShell id="tre-saas">
      <div class="saas-frame">
        <aside class="saas-sidebar" aria-label="Workspace navigation">
          <a class="saas-brand" href="/">
            <strong>tre</strong> <span>saas</span>
          </a>
          <nav class="tre-ui-nav saas-nav">
            <a href="/" aria-current="page">Projects</a>
            <a href="/?status=active">Active</a>
            <a href="/?status=paused">Paused</a>
            <a href="/login">Sign in</a>
          </nav>
          <div class="saas-sidebar-foot">
            <button
              type="button"
              class="tre-ui-button"
              data-variant="outline"
              commandfor="cmd-palette"
              command="show-modal"
            >
              Quick Jump <kbd>⌘K</kbd>
            </button>
          </div>
        </aside>

        <div class="saas-main">
          <header class="saas-topbar">
            <span>Workspace · Production</span>
            <code>Gióng Runtime · Zero-JS Safe</code>
          </header>
          <main class="saas-content">
            <Slot />
          </main>
        </div>
      </div>

      <dialog id="cmd-palette" class="tre-ui-dialog" tre:shortcut="mod+k">
        <h2>Quick Jump</h2>
        <p class="saas-muted">Navigate without leaving the keyboard.</p>
        <nav class="saas-cmd-list">
          <a href="/">All projects</a>
          <a href="/?status=active">Filter: Active projects</a>
          <a href="/?status=paused">Filter: Paused projects</a>
          <a href="/login">Account / Sign in</a>
        </nav>
        <form method="dialog">
          <button type="submit" class="tre-ui-button" data-variant="ghost">Close (Esc)</button>
        </form>
      </dialog>
    </AppShell>
  );
}
