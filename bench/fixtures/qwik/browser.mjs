import assert from "node:assert/strict";
import { chromium } from "playwright";
import { chromiumTransfer } from "../chromium-metrics.mjs";

const urls = process.argv.slice(2);
if (!urls.length) throw new Error("Pass one or more counter URLs");
const samples = Number(process.env.TRE_BROWSER_SAMPLES ?? 1);
assert.ok(Number.isSafeInteger(samples) && samples > 0, "TRE_BROWSER_SAMPLES must be a positive integer");

const browser = await chromium.launch({ executablePath: process.env.TRE_BROWSER_EXECUTABLE });
const browserVersion = browser.version();

async function probe(url, javaScriptEnabled, sample) {
  const context = await browser.newContext({ javaScriptEnabled, serviceWorkers: "block" });
  try {
    const page = await context.newPage();
    const transfer = await chromiumTransfer(context, page);
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("response", (response) => {
      if (response.status() >= 400 && response.request().resourceType() === "script") {
        errors.push(`script ${response.status()} ${response.url()}`);
      }
    });
    const response = await page.goto(url, { waitUntil: "load" });
    assert.equal(response.status(), 200);
    assert.match(await response.text(), /Resumable Counter/);
    const counter = page.locator("#count");
    assert.equal(await counter.textContent(), "42");
    const initialTransfer = await transfer();
    assert.ok(initialTransfer.documentBytes > 0, "Chromium must report real document transfer");

    async function clickAndMeasure(selector, expected) {
      await page.evaluate(({ selector, expected }) => {
        const output = document.querySelector("#count");
        window.treBenchClick = null;
        document.querySelector(selector).addEventListener("click", (event) => {
          const started = performance.now();
          const observer = new MutationObserver(() => {
            if (output.textContent !== expected) return;
            observer.disconnect();
            window.treBenchClick = {
              trusted: event.isTrusted,
              navigationToClickMs: started,
              clickToUpdateMs: performance.now() - started,
            };
          });
          observer.observe(output, { childList: true, characterData: true, subtree: true });
        }, { capture: true, once: true });
      }, { selector, expected });
      await page.locator(selector).click();
      await page.waitForFunction(() => window.treBenchClick !== null);
      const timing = await page.evaluate(() => window.treBenchClick);
      assert.ok(timing.trusted, "Measure a browser-dispatched input event");
      return timing;
    }

    let timings = {};
    if (javaScriptEnabled) {
      timings = {
        firstClick: await clickAndMeasure("#inc", "43"),
        secondClick: await clickAndMeasure("#dec", "42"),
      };
    } else {
      await page.locator("#inc").click();
      assert.equal(await counter.textContent(), "42");
    }

    assert.deepEqual(errors, []);
    console.log(JSON.stringify({
      url, javaScriptEnabled, sample, browserVersion, initialTransfer, finalTransfer: await transfer(), ...timings,
    }));
  } finally {
    await context.close();
  }
}

try {
  for (const url of urls) await probe(url, false, 1);
  const reversed = [...urls].reverse();
  for (let sample = 1; sample <= samples; sample++) {
    const order = sample % 2 === 0 ? reversed : urls;
    for (const url of order) await probe(url, true, sample);
  }
} finally {
  await browser.close();
}
