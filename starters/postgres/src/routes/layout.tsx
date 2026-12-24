import "./dots.css";
import { AppShell } from "@tre/ui/ui.view.tsx";

export default function AppLayout() {
  return (
    <AppShell id="app-layout">
      <a class="dots-skip" href="#main-content">Skip to content</a>
      <header class="dots-top">
        <div class="dots-top-inner">
          <a class="dots-brand" href="/notes" tre:nav>
            <span class="dots-mark" aria-hidden="true"><i></i><i></i><i></i></span>
            <span>tre<span class="dots-brand-divider"></span>Dots</span>
          </a>
          <a class="dots-docs" href="https://github.com/concacotdua/tre-framework">Tre Framework <span aria-hidden="true">↗</span></a>
        </div>
      </header>
      <Slot />
      <footer class="dots-footer">
        <span>Tre Dots</span>
        <a href="https://github.com/giong-run/Giong">Runtime by Gióng <span aria-hidden="true">↗</span></a>
      </footer>
    </AppShell>
  );
}
