(() => {
  if (document.querySelector("tre-dev-indicator")) return;

  const host = document.createElement("tre-dev-indicator");
  host.hidden = true;
  const root = host.attachShadow({ mode: "open" });
  const mark = '<span class="bamboo-mark" aria-hidden="true"><i></i><i></i><i></i></span>';
  root.innerHTML = `
    <button class="toggle" type="button" aria-label="Tre dev tools"
      aria-controls="tre-dev-panel" aria-expanded="false">
      ${mark}<span class="wordmark">tre <span>dev</span></span>
    </button>
    <section id="tre-dev-panel" aria-label="Tre dev tools" hidden>
      <header class="panel-header">
        <div class="panel-title">${mark}<h2>Tre Dev</h2></div>
        <button class="close" type="button" aria-label="Close Tre dev tools"><span aria-hidden="true"></span></button>
      </header>
      <div class="panel-body">
        <div class="build">
          <div class="build-status">
            <p class="status" data-state="loading" role="status">Fetching build status…</p>
            <span class="build-time" aria-label="Last build time" data-field="duration">—</span>
          </div>
          <p class="path"><span>Path</span><code data-field="path"></code></p>
        </div>
        <div class="diagnostics" hidden></div>
        <div class="trace">
          <div class="section-title">
            <h3>Request trace</h3>
            <button class="capture" type="button"><span class="capture-dot" aria-hidden="true"></span>Capture next 5s</button>
          </div>
          <p class="trace-status" role="status"></p>
          <div class="trace-results"></div>
        </div>
        <details class="runtime">
          <summary><span>Gióng runtime</span><code data-field="driver">—</code></summary>
          <dl>
            <dt>Generation</dt><dd data-field="generation">—</dd>
            <dt>Worker tasks</dt><dd data-field="tasks">—</dd>
            <dt>I/O in flight</dt><dd data-field="inflight">—</dd>
            <dt>Live subscribers</dt><dd data-field="live-active">—</dd>
            <dt>Slow clients pruned</dt><dd data-field="live-pruned">—</dd>
            <dt>Oversized updates</dt><dd data-field="live-oversize">—</dd>
            <dt>PG reconnects</dt><dd data-field="live-pg">—</dd>
            <dt>PG notification resyncs</dt><dd data-field="live-pg-resyncs">—</dd>
          </dl>
        </details>
      </div>
    </section>`;

  const toggle = root.querySelector(".toggle");
  const close = root.querySelector(".close");
  const panel = root.querySelector("section");
  const status = root.querySelector(".status");
  const diagnostics = root.querySelector(".diagnostics");
  const capture = root.querySelector(".capture");
  const traceStatus = root.querySelector(".trace-status");
  const traceResults = root.querySelector(".trace-results");
  const fields = Object.fromEntries([...root.querySelectorAll("[data-field]")]
    .map((field) => [field.dataset.field, field]));
  let timer;
  let pending = false;
  let startingTrace = false;
  let lastDiagnostics;
  let buildDiagnostics = [];
  let handlerDiagnostic;
  let handlerErrorSequence = 0;
  let lastTrace;

  function setStatus(message, state) {
    if (status.textContent !== message) status.textContent = message;
    status.dataset.state = state;
  }

  function element(tag, text) {
    const node = document.createElement(tag);
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function sourceLink({ editor_path, line, column }, label) {
    const editor = element("a", label);
    const path = editor_path.split("/").map(encodeURIComponent).join("/");
    editor.href = `vscode://file${path}:${line}:${column}`;
    return editor;
  }

  function renderDiagnostics() {
    const items = handlerDiagnostic ? [handlerDiagnostic, ...buildDiagnostics] : buildDiagnostics;
    const snapshot = JSON.stringify(items);
    if (snapshot === lastDiagnostics) return;
    lastDiagnostics = snapshot;
    if (diagnostics.contains(root.activeElement)) close.focus();
    diagnostics.hidden = !items.length;
    diagnostics.replaceChildren(...items.map(({ code, message, source }) => {
      const item = element("article");
      item.append(element("strong", code), element("p", message));
      if (source) {
        const { file, editor_path, line, column, lines } = source;
        const details = element("details");
        details.append(element("summary", `${file}:${line}:${column}`));
        const code = element("pre");
        code.tabIndex = 0;
        for (const row of lines) {
          const text = `${row.number}  ${row.text}\n`;
          code.append(element(row.number === line ? "mark" : "span", text));
        }
        details.append(code, sourceLink({ editor_path, line, column }, "Open in VS Code"));
        item.append(details);
      }
      return item;
    }));
  }

  function handlerFrame(stack) {
    if (typeof stack !== "string") return null;
    for (const [, address, line, column] of stack.slice(0, 12_000).matchAll(/(https?:\/\/[^\s()@]+):(\d+):(\d+)/g)) {
      let url;
      try { url = new URL(address); } catch { continue; }
      if (url.origin === location.origin && /^\/_tre\/c_[a-f0-9]+-[a-f0-9]+\.js$/.test(url.pathname)) {
        return { path: url.pathname, line, column };
      }
    }
    return null;
  }

  document.addEventListener("tre:handler-error", ({ detail: error }) => {
    const sequence = ++handlerErrorSequence;
    const diagnostic = {
      code: "Handler error",
      message: String(error?.message ?? error).slice(0, 500),
      source: null,
    };
    handlerDiagnostic = diagnostic;
    renderDiagnostics();
    const frame = handlerFrame(error?.stack);
    if (!frame) return;
    const query = new URLSearchParams(frame);
    fetch(`/_tre/dev-source?${query}`, { cache: "no-store", signal: AbortSignal.timeout(2000) })
      .then(async (response) => {
        if (!response.ok) return;
        const source = await response.json();
        if (sequence !== handlerErrorSequence) return;
        diagnostic.source = source;
        renderDiagnostics();
      }).catch(() => {});
  });

  const milliseconds = (microseconds) => `${(microseconds / 1000).toFixed(2)} ms`;

  function renderTrace(trace) {
    const snapshot = JSON.stringify(trace);
    if (snapshot === lastTrace) return;
    lastTrace = snapshot;
    capture.disabled = trace.state === "recording";
    traceResults.replaceChildren();
    if (trace.state === "idle") {
      traceStatus.textContent = "";
      return;
    }
    if (trace.state === "recording") {
      traceStatus.textContent = "Recording… Reload or interact with the app.";
      return;
    }
    if (trace.state === "stale") {
      traceStatus.textContent = "The app rebuilt. Start a new capture to see current source locations.";
      return;
    }
    const interrupted = trace.abandoned ? ` · ${trace.abandoned} interrupted` : "";
    traceStatus.textContent = trace.completed
      ? `Showing ${trace.requests.length} slowest of ${trace.completed} completed${interrupted}`
      : `No app requests completed${interrupted}`;
    traceResults.replaceChildren(...trace.requests.map((request) => {
      const details = element("details");
      const summary = element("summary");
      const route = element("code", request.route);
      const status = element("span", String(request.status));
      status.className = request.status >= 400 ? "request-status error" : "request-status";
      const total = element("span", milliseconds(request.total_us));
      total.className = "request-time";
      summary.append(route, status, total);
      details.append(summary);
      const timings = element("dl");
      for (const [label, key] of [
        ["Receive", "read_us"], ["Handler work", "poll_us"], ["Pool wait", "pool_us"],
        ["DB / cache", "query_us"], ["Upstream", "upstream_us"], ["Other handler time", "other_us"],
        ["Response write", "write_us"], ["Worker blocked", "blocked_us"],
      ]) {
        timings.append(element("dt", label), element("dd", milliseconds(request[key])));
      }
      details.append(timings);
      if (request.source) {
        const { file, line, column } = request.source;
        details.append(sourceLink(request.source, `Open ${file}:${line}:${column} in VS Code`));
      }
      return details;
    }));
  }

  capture.addEventListener("click", async () => {
    startingTrace = true;
    capture.disabled = true;
    try {
      const response = await fetch("/_tre/dev-trace", {
        method: "POST", signal: AbortSignal.timeout(2000),
      });
      if (!response.ok) throw new Error(response.status === 409
        ? "Another capture is already running." : "Could not start capture.");
      renderTrace({ state: "recording" });
    } catch (error) {
      lastTrace = undefined;
      traceStatus.textContent = error instanceof Error ? error.message : "Could not start capture.";
      capture.disabled = false;
    } finally {
      startingTrace = false;
    }
  });

  async function refresh() {
    if (pending || panel.hidden || document.hidden) return;
    pending = true;
    fields.path.textContent = location.pathname;
    try {
      const response = await fetch("/_tre/dev-status", {
        cache: "no-store", signal: AbortSignal.timeout(2000),
      });
      if (!response.ok) throw new Error("Dev status unavailable");
      const { build, driver, tasks, inflight, trace, live_regions } = await response.json();
      fields.generation.textContent = build.generation;
      fields.duration.textContent = `${build.duration_ms} ms`;
      fields.driver.textContent = driver;
      fields.tasks.textContent = tasks;
      fields.inflight.textContent = inflight;
      fields["live-active"].textContent = live_regions?.active_subscribers ?? "—";
      fields["live-pruned"].textContent = live_regions?.pruned_slow_clients ?? "—";
      fields["live-oversize"].textContent = live_regions?.oversize_drops ?? "—";
      fields["live-pg"].textContent = live_regions?.pg_reconnects ?? "—";
      fields["live-pg-resyncs"].textContent = live_regions?.pg_resyncs ?? "—";
      if (build.errors) {
        const label = build.errors === 1 ? "error" : "errors";
        setStatus(`Rebuild failed · ${build.errors} ${label}. Serving the last good build.`, "error");
      } else {
        setStatus("Build ready", "ready");
      }
      buildDiagnostics = build.diagnostics;
      renderDiagnostics();
      if (!startingTrace) renderTrace(trace);
    } catch {
      setStatus("Dev status unavailable", "error");
    } finally {
      pending = false;
    }
  }

  function setOpen(open) {
    panel.hidden = !open;
    toggle.setAttribute("aria-expanded", String(open));
    clearInterval(timer);
    if (open) {
      void refresh();
      timer = setInterval(refresh, 1500);
      close.focus();
    } else {
      toggle.focus();
    }
  }

  toggle.addEventListener("click", () => setOpen(panel.hidden));
  close.addEventListener("click", () => setOpen(false));
  root.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || panel.hidden) return;
    event.stopPropagation();
    setOpen(false);
  });

  const stylesheet = document.createElement("link");
  stylesheet.rel = "stylesheet";
  stylesheet.href = "/_tre/dev-indicator.css";
  stylesheet.addEventListener("load", () => { host.hidden = false; }, { once: true });
  root.prepend(stylesheet);
  document.body.append(host);
})();
