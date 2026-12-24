import assert from "node:assert/strict";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";

const [proxyPort, controlPath, bridgePort, currentPort, candidatePort, faultPort, tlsCert, tlsKey, assetRoot] = process.argv.slice(2);
const database = new URL(process.env.TRE_DATABASE_URL);
const loopback = "127.0.0.1";
const backends = new Map([["current", +currentPort], ["candidate", +candidatePort], ["fault", +faultPort]]);
let active = "current";
let databaseMode = "online";
const peers = new Map();
const replicaNames = ["current", "candidate"];
const healthy = new Set();
let nextReplica = 0;

async function checkReplicas() {
  await Promise.all(replicaNames.map(async (name) => {
    try {
      const response = await fetch(`http://${loopback}:${backends.get(name)}/_tre/ready`,
        { signal: AbortSignal.timeout(400) });
      await response.text();
      if (response.status === 200) { healthy.add(name); return; }
    } catch { /* Treat an unreachable replica as unavailable. */ }
    healthy.delete(name);
  }));
  if (active === "pool") setTimeout(checkReplicas, 100).unref();
}

function forward(source, destination) {
  source.on("data", (bytes) => {
    if (databaseMode === "online" && !destination.write(bytes)) source.pause();
  });
  destination.on("drain", () => source.resume());
}

const bridge = net.createServer((client) => {
  client.on("error", () => {});
  if (databaseMode === "offline") { client.destroy(); return; }
  if (databaseMode === "blackhole") {
    peers.set(client, null);
    client.on("close", () => peers.delete(client));
    client.resume();
    return;
  }
  const databaseSocket = net.createConnection({ host: database.hostname, port: +(database.port || 5432) });
  databaseSocket.on("error", () => client.destroy());
  peers.set(client, databaseSocket);
  client.on("close", () => { peers.delete(client); databaseSocket.destroy(); });
  databaseSocket.on("close", () => client.destroy());
  forward(client, databaseSocket);
  forward(databaseSocket, client);
});

// Allow 200 arrivals/s to reach Tre while an entire second of database requests is pending.
const agent = new http.Agent({ keepAlive: true, maxSockets: 256 });
const hopHeaders = ["connection", "keep-alive", "transfer-encoding", "te", "trailer", "upgrade",
  "proxy-authorization", "proxy-connection", "proxy-authenticate"];
function endToEnd(headers) {
  const hop = new Set([...hopHeaders, ...(headers.connection ?? "").split(",").map((part) => part.trim().toLowerCase())]);
  return Object.fromEntries(Object.entries(headers).filter(([key]) => !hop.has(key)));
}
const assets = new Map();
const assetTypes = { js: "text/javascript; charset=utf-8", css: "text/css; charset=utf-8", wasm: "application/wasm" };
for (const generation of readdirSync(assetRoot)) {
  assert.match(generation, /^[a-f0-9]{64}$/);
  for (const name of readdirSync(`${assetRoot}/${generation}`)) {
    const type = assetTypes[name.split(".").at(-1)];
    assert.ok(type, `Unknown staged asset type: ${name}`);
    const body = readFileSync(`${assetRoot}/${generation}/${name}`);
    const gzip = Bun.gzipSync(body);
    const etag = (data) => `"${createHash("sha256").update(data).digest("hex")}"`;
    assets.set(`/_tre/releases/${generation}/${name}`, { type, body, gzip, etag: etag(body), gzipEtag: etag(gzip) });
  }
}

const proxy = https.createServer({ cert: readFileSync(tlsCert), key: readFileSync(tlsKey) }, (request, response) => {
  const pathname = request.url.split("?", 1)[0];
  if (pathname.startsWith("/_tre/releases/")) {
    if (!["GET", "HEAD"].includes(request.method)) { response.writeHead(405, { allow: "GET, HEAD" }).end(); return; }
    const asset = assets.get(pathname);
    if (!asset) { response.writeHead(404, { "cache-control": "no-store" }).end(); return; }
    const encoding = (request.headers["accept-encoding"] ?? "").split(",").find((part) => /^\s*gzip(?:\s*;|\s*$)/i.test(part));
    const weight = encoding?.match(/;\s*q=([0-9.]+)/)?.[1];
    const gzip = encoding && Number(weight ?? 1) > 0 && asset.gzip.length < asset.body.length;
    const bytes = gzip ? asset.gzip : asset.body;
    const etag = gzip ? asset.gzipEtag : asset.etag;
    const headers = { "content-type": asset.type, "cache-control": "public, max-age=31536000, immutable",
      vary: "Accept-Encoding", etag, "x-pilot-upstream": "assets", ...(gzip ? { "content-encoding": "gzip" } : {}) };
    if (request.headers["if-none-match"] === etag) { response.writeHead(304, headers).end(); return; }
    response.writeHead(200, { ...headers, "content-length": bytes.length });
    response.end(request.method === "HEAD" ? undefined : bytes);
    return;
  }
  const replicas = active === "pool" ? replicaNames.filter((name) => healthy.has(name)) : [active];
  if (replicas.length === 0) { response.writeHead(503).end("No ready pilot replica"); return; }
  const selected = replicas[nextReplica++ % replicas.length];
  const upstream = http.request({ host: loopback, port: backends.get(selected), method: request.method,
    path: request.url, headers: { ...endToEnd(request.headers), "x-forwarded-proto": "https" }, agent }, (reply) => {
    response.writeHead(reply.statusCode, { ...endToEnd(reply.headers), "x-pilot-upstream": selected });
    reply.on("error", () => response.destroy());
    reply.pipe(response);
  });
  upstream.setTimeout(6000, () => upstream.destroy());
  upstream.on("error", () => {
    if (active === "pool") healthy.delete(selected);
    if (response.headersSent) response.destroy();
    else response.writeHead(502, { "x-pilot-upstream": selected }).end("Pilot origin unavailable");
  });
  response.on("close", () => { if (!response.writableFinished) upstream.destroy(); });
  request.pipe(upstream);
});

const control = http.createServer(async (request, response) => {
  const [, area, value] = request.url.split("/");
  if (request.method !== "POST") { response.writeHead(405).end(); return; }
  if (area === "origin" && backends.has(value)) active = value;
  else if (area === "origin" && value === "pool") {
    if (active !== "pool") {
      active = "pool";
      await checkReplicas();
    }
  }
  else if (area === "postgres" && ["offline", "blackhole", "online"].includes(value)) {
    const previous = databaseMode;
    databaseMode = value;
    for (const [peer, upstream] of peers) {
      if (value === "blackhole") {
        peer.resume();
        upstream?.resume();
      } else if (previous !== "online" || value === "offline") peer.destroy();
    }
  } else { response.writeHead(404).end(); return; }
  response.writeHead(204).end();
});

assert.ok(database.hostname);
bridge.listen(+bridgePort, loopback);
proxy.listen(+proxyPort, loopback);
control.listen(controlPath);
