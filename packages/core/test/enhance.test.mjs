import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "bun:test";
import { bootEnhancement, handleEnhancedSubmit, handleNavClick } from "../src/enhance.ts";

const base = "https://tre.test/";
const rootSelector = "[tre\\:container]";
const releaseSelector = 'meta[name="tre-release"]';
const originalGlobals = new Map();

function element(attributes = {}) {
  const attrs = new Map(Object.entries(attributes));
  return {
    baseURI: base,
    getAttribute: (key) => attrs.get(key) ?? null,
    hasAttribute: (key) => attrs.has(key),
    setAttribute: (key, value) => attrs.set(key, value),
    removeAttribute: (key) => attrs.delete(key),
  };
}

function documentFixture(release = "release-a") {
  const doc = {
    title: "Initial",
    head: { querySelectorAll: () => [], append() {} },
    querySelector(selector) {
      if (selector === releaseSelector) return element({ content: release });
      if (selector === rootSelector) return doc.root;
      return null;
    },
    root: {
      replaceWith: (next) => { doc.root = next; },
    },
    querySelectorAll: () => [],
    getElementById: () => null,
    createElement: () => element(),
  };
  return doc;
}

function event(properties = {}) {
  return {
    button: 0,
    defaultPrevented: false,
    submitter: null,
    preventDefault() { this.defaultPrevented = true; },
    ...properties,
  };
}

function postForm() {
  let notice;
  return {
    ...element({ method: "post", action: "/save" }),
    enctype: "application/x-www-form-urlencoded",
    closest: () => null,
    querySelector: () => notice,
    prepend(next) {
      notice = next;
      next.remove = () => { notice = undefined; };
    },
  };
}

function html(title, release = "release-a") {
  return new Response(JSON.stringify({ title, release }), { headers: { "content-type": "text/html; charset=utf-8" } });
}

function stub(name, value) {
  if (!originalGlobals.has(name)) originalGlobals.set(name, Object.getOwnPropertyDescriptor(globalThis, name));
  Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
}

let assigned;
let pushed;
let reloads;
beforeEach(() => {
  assigned = [];
  pushed = [];
  reloads = 0;
  stub("document", documentFixture());
  stub("location", {
    href: base, origin: new URL(base).origin, pathname: "/", search: "",
    assign: (url) => assigned.push(url),
    reload: () => { reloads++; },
  });
  stub("history", {
    pushState(_state, _unused, url) {
      pushed.push(url);
      const current = new URL(url);
      Object.assign(location, { href: url, pathname: current.pathname, search: current.search });
    },
  });
  stub("window", { scrollTo() {} });
  stub("DOMParser", class {
    parseFromString(body) {
      const { title, release } = JSON.parse(body);
      const next = documentFixture(release);
      next.title = title;
      next.root = { ...element(), querySelector: () => null, focus() {} };
      return next;
    }
  });
});

afterEach(() => {
  for (const [name, descriptor] of originalGlobals) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor);
    else Reflect.deleteProperty(globalThis, name);
  }
  originalGlobals.clear();
});

test("enhancement has one delegated listener and lets back navigation reload the document", async () => {
  const listeners = new Map();
  const windowListeners = new Map();
  document.addEventListener = (type, callback) => {
    assert.ok(!listeners.has(type));
    listeners.set(type, callback);
  };
  document.defaultView = { addEventListener: (type, callback) => windowListeners.set(type, callback) };
  const response = Promise.withResolvers();
  const committed = Promise.withResolvers();
  const pushState = history.pushState;
  history.pushState = (...args) => {
    pushState(...args);
    committed.resolve();
  };
  stub("fetch", () => response.promise);
  bootEnhancement(document);
  bootEnhancement(document);
  const click = event({ target: { closest: () => element({ href: "/next" }) } });
  listeners.get("click")(click);
  assert.equal(click.defaultPrevented, true);
  response.resolve(html("Next"));
  await committed.promise;
  assert.deepEqual(pushed, [base + "next"]);
  location.pathname = "/";
  windowListeners.get("popstate")();
  assert.equal(reloads, 1);
});

test("a stale navigation body cannot overwrite a newer page", async () => {
  const oldBody = Promise.withResolvers();
  const bodyRead = Promise.withResolvers();
  let oldSignal;
  stub("fetch", (url, { signal }) => {
    if (url.pathname === "/slow") {
      oldSignal = signal;
      const res = html("Slow");
      res.text = () => {
        bodyRead.resolve();
        return oldBody.promise;
      };
      return Promise.resolve(res);
    }
    return Promise.resolve(html("Fast"));
  });
  const slow = handleNavClick(element({ href: "/slow" }), event());
  await bodyRead.promise;
  await handleNavClick(element({ href: "/fast" }), event());
  assert.equal(oldSignal.aborted, true);
  oldBody.resolve(JSON.stringify({ title: "Slow", release: "release-a" }));
  await slow;
  assert.equal(document.title, "Fast");
  assert.deepEqual(pushed, [base + "fast"]);
  assert.deepEqual(assigned, []);
});

test("a queued view transition skips its update when a newer navigation commits first", async () => {
  const transitionStarted = Promise.withResolvers();
  const transitionDone = Promise.withResolvers();
  document.startViewTransition = (update) => {
    transitionStarted.resolve(update);
    return { updateCallbackDone: transitionDone.promise };
  };
  stub("fetch", async (url) => html(url.pathname));
  const slow = handleNavClick(element({ href: "/old" }), event());
  const update = await transitionStarted.promise;
  document.startViewTransition = undefined;
  await handleNavClick(element({ href: "/new" }), event());
  update();
  transitionDone.resolve();
  await slow;
  assert.equal(document.title, "/new");
  assert.deepEqual(pushed, [base + "new"]);
});

test("network and release failures use the native GET, while modified links remain native", async () => {
  let requests = 0;
  stub("fetch", async (url) => {
    requests++;
    if (url.pathname === "/offline") throw new Error("connection lost");
    return html("Changed release", "release-b");
  });
  for (const props of [{ button: 1 }, { metaKey: true }, { ctrlKey: true }, { defaultPrevented: true }]) {
    const click = event(props);
    await handleNavClick(element({ href: "/new" }), click);
    assert.equal(click.defaultPrevented, Boolean(props.defaultPrevented));
  }
  for (const attrs of [{ href: "#section" }, { href: "/new", target: "_blank" }, { href: "/new", download: "" }]) {
    const click = event();
    await handleNavClick(element(attrs), click);
    assert.equal(click.defaultPrevented, false);
  }
  assert.equal(requests, 0);
  await handleNavClick(element({ href: "/offline" }), event());
  await handleNavClick(element({ href: "/new" }), event());
  assert.deepEqual(assigned, [base + "offline", base + "new"]);
  assert.equal(document.title, "Initial");
});

test("a failed enhanced POST preserves the form and is sent once with the submitter value", async () => {
  const form = postForm();
  const submitter = element({ formaction: "/publish" });
  const result = Promise.withResolvers();
  stub("FormData", function (element, button) {
    assert.equal(element, form);
    assert.equal(button, submitter);
    return [["title", "Draft"], ["commit", "publish"]];
  });
  let requests = 0;
  stub("fetch", (url, opts) => {
    requests++;
    assert.equal(url.href, base + "publish");
    assert.equal(opts.method, "POST");
    assert.equal(String(opts.body), "title=Draft&commit=publish");
    return result.promise;
  });
  const first = event({ submitter });
  const submission = handleEnhancedSubmit(form, first);
  assert.equal(first.defaultPrevented, true);
  assert.equal(form.getAttribute("aria-busy"), "true");
  const duplicate = event({ submitter });
  await handleEnhancedSubmit(form, duplicate);
  assert.equal(duplicate.defaultPrevented, true);
  assert.equal(requests, 1);
  result.reject(new Error("lost response"));
  await submission;
  assert.equal(form.getAttribute("aria-busy"), null);
  assert.match(form.querySelector().textContent, /could not confirm/);
  assert.deepEqual(assigned, []);
  assert.deepEqual(pushed, []);
});

test("a database 503 preserves the draft without retrying the POST", async () => {
  const form = postForm();
  const fields = [["title", "Draft"]];
  stub("FormData", function () { return fields; });
  let requests = 0;
  stub("fetch", async (_url, options) => {
    requests++;
    assert.equal(options.method, "POST");
    assert.equal(String(options.body), "title=Draft");
    return Response.json({ detail: "Database operation exceeded its deadline" }, { status: 503 });
  });
  await handleEnhancedSubmit(form, event());
  assert.equal(requests, 1);
  assert.deepEqual(fields, [["title", "Draft"]]);
  assert.equal(form.getAttribute("aria-busy"), null);
  assert.match(form.querySelector().textContent, /could not confirm/);
  assert.deepEqual(assigned, []);
  assert.deepEqual(pushed, []);
});

test("GET and multipart forms retain their native submit behavior", async () => {
  stub("fetch", () => assert.fail("fetch called on a native submission"));
  const form = postForm();
  const get = event({ submitter: element({ formmethod: "get" }) });
  await handleEnhancedSubmit(form, get);
  assert.equal(get.defaultPrevented, false);
  const multipart = event({ submitter: element({ formenctype: "multipart/form-data" }) });
  await handleEnhancedSubmit(form, multipart);
  assert.equal(multipart.defaultPrevented, false);
});

test("an already sent POST may finish after navigation without replacing the new page", async () => {
  const result = Promise.withResolvers();
  stub("FormData", function () { return [["title", "Draft"]]; });
  let signal;
  stub("fetch", (url, opts) => {
    if (opts.method === "POST") {
      signal = opts.signal;
      return result.promise;
    }
    return Promise.resolve(html("New page"));
  });
  const submission = handleEnhancedSubmit(postForm(), event());
  await handleNavClick(element({ href: "/next" }), event());
  assert.equal(signal.aborted, false);
  result.resolve(html("Previous form result"));
  await submission;
  assert.equal(document.title, "New page");
  assert.deepEqual(pushed, [base + "next"]);
});

test("a successful POST redirect across releases falls back to a document GET", async () => {
  stub("FormData", function () { return [["title", "Draft"]]; });
  let requests = 0;
  stub("fetch", async () => {
    requests++;
    const response = html("New release", "release-b");
    Object.defineProperties(response, {
      redirected: { value: true },
      url: { value: base + "saved" },
    });
    return response;
  });
  await handleEnhancedSubmit(postForm(), event());
  assert.equal(requests, 1);
  assert.deepEqual(pushed, []);
  assert.deepEqual(assigned, [base + "saved"]);
});

test("shared inline CSS survives enhanced navigation; changed inline CSS requires a full document policy", async () => {
  const style = (path, textContent) => ({ ...element({ "data-tre-style": path }), tagName: "STYLE", textContent });
  const shared = style("/_tre/shared.css", ".card{color:red}");
  document.head.querySelectorAll = () => [shared];
  let appended = 0;
  document.head.append = () => { appended++; };
  stub("DOMParser", class {
    parseFromString(body) {
      const { title, release } = JSON.parse(body);
      const next = documentFixture(release);
      next.title = title;
      next.root = { ...element(), querySelector: () => null, focus() {} };
      next.head.querySelectorAll = () => title === "same" ? [style("/_tre/shared.css", ".card{color:red}")]
        : [style("/_tre/new.css", ".card{color:blue}")];
      return next;
    }
  });
  stub("fetch", async (url) => html(url.pathname.slice(1)));
  await handleNavClick(element({ href: "/same" }), event());
  assert.equal(document.title, "same");
  assert.deepEqual(pushed, [base + "same"]);
  assert.equal(appended, 0);
  await handleNavClick(element({ href: "/different" }), event());
  assert.deepEqual(assigned, [base + "different"]);
  assert.equal(document.title, "same");
  assert.equal(appended, 0);
});
