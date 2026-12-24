import { readFileSync } from "node:fs";

const certificate = process.env.TRE_PILOT_CA;
const tls = certificate ? { ca: readFileSync(certificate, "utf8") } : undefined;

export function pilotFetch(url, options) {
  return fetch(url, tls ? { ...options, tls } : options);
}

export function chromiumOptions() {
  // The staging server presents a short-lived loopback cert. Trust its exact public key.
  const spki = process.env.TRE_PILOT_CERT_SPKI;
  return { executablePath: process.env.TRE_BROWSER_EXECUTABLE,
    args: spki ? [`--ignore-certificate-errors-spki-list=${spki}`] : [] };
}
