import { clockMs, runArrivalLane } from "./arrival-lane.mjs";
import { read } from "./request.mjs";

self.addEventListener("message", async ({ data }) => {
  try {
    await runArrivalLane({ ...data, read, publish: window => self.postMessage(window) });
  } catch (error) {
    self.postMessage({ error: String(error?.stack ?? error) });
  }
}, { once: true });
self.postMessage({ ready: clockMs() });
