import { readFileSync } from "node:fs";

const base = "https://ingress:8443";
const tls = { ca: readFileSync("/stage/tls/cert.pem", "utf8") };
const requireGzip = process.env.TRE_STAGING_REQUIRE_GZIP === "1";
const routes = [["/", "Build on Gióng"], ["/", "Explore modules"],
  ["/?q=postgresql", "Gióng PostgreSQL"], ["/modules/giong-web", "When to use it"]];

export async function request(path, options = {}) {
  return fetch(`${base}${path}`, { tls, signal: AbortSignal.timeout(2000), ...options });
}

export async function read(index, probeId) {
  const [path, marker] = routes[index % routes.length];
  try {
    const response = await request(path, probeId ? { headers: { "X-Tre-Probe-Id": probeId } } : {});
    const body = await response.text();
    return { status: response.status, replica: response.headers.get("x-catalog-replica"),
      ok: response.status === 200 && body.includes(marker) &&
        (!requireGzip || response.headers.get("content-encoding") === "gzip") };
  } catch { return { status: 0, ok: false }; }
}
