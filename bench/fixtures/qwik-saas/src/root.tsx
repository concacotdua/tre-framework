import { component$ } from "@builder.io/qwik";
import { QwikCityProvider, RouterOutlet } from "@builder.io/qwik-city";
import "./tre-ui.css";
import "./saas.css";

export default component$(() => (
  <QwikCityProvider>
    <head><meta charSet="utf-8" /><meta name="viewport" content="width=device-width, initial-scale=1" /><title>Workspace Projects</title></head>
    <body>
      <div id="tre-saas" class="tre-ui-shell">
        <div class="saas-frame">
          <aside class="saas-sidebar" aria-label="Workspace navigation">
            <a class="saas-brand" href="/"><strong>tre</strong> <span>saas</span></a>
            <nav class="tre-ui-nav saas-nav">
              <a href="/" aria-current="page">Projects</a>
              <a href="/?status=active">Active</a>
              <a href="/?status=paused">Paused</a>
              <a href="/login">Sign in</a>
            </nav>
            <div class="saas-sidebar-foot">
              <button type="button" class="tre-ui-button" data-variant="outline" commandfor="cmd-palette" command="show-modal">
                Quick Jump <kbd>⌘K</kbd>
              </button>
            </div>
          </aside>
          <div class="saas-main">
            <header class="saas-topbar"><span>Workspace · Production</span><code>Qwik City · Bench reference</code></header>
            <main class="saas-content"><RouterOutlet /></main>
          </div>
        </div>
        <dialog id="cmd-palette" class="tre-ui-dialog">
          <h2>Quick Jump</h2>
          <p class="saas-muted">Navigate without leaving the keyboard.</p>
          <nav class="saas-cmd-list">
            <a href="/">All projects</a>
            <a href="/?status=active">Filter: Active projects</a>
            <a href="/?status=paused">Filter: Paused projects</a>
            <a href="/login">Account / Sign in</a>
          </nav>
          <form method="dialog"><button class="tre-ui-button" data-variant="ghost">Close (Esc)</button></form>
        </dialog>
      </div>
    </body>
  </QwikCityProvider>
));
