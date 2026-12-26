/** Opt in to the built-in database session for a page route. */
export type SessionPolicy = "login" | "required" | "logout";

/** Request context on a route exporting session = "required". */
export interface SessionContext {
  user: { id: string };
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function toBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function fromBase64Url(value: string): Uint8Array | null {
  try {
    const padded = value.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (value.length % 4)) % 4);
    const binary = atob(padded);
    const out = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
    return out;
  } catch {
    return null;
  }
}

function timingSafeEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
  return diff === 0;
}

async function importHmacKey(secret: string): Promise<CryptoKey> {
  if (secret.length < 16) {
    throw new Error("@tre/auth secret must be at least 16 characters long");
  }
  return crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign", "verify"],
  );
}

export interface SessionOptions {
  secret: string;
  cookieName?: string;
  maxAgeSeconds?: number;
  secure?: boolean;
  sameSite?: "Lax" | "Strict" | "None";
  path?: string;
}

export function createSessionCodec<T extends Record<string, unknown>>(options: SessionOptions) {
  const cookieName = options.cookieName ?? "tre_session";
  const maxAgeSeconds = options.maxAgeSeconds ?? 60 * 60 * 24 * 7;
  const secure = options.secure ?? true;
  const sameSite = options.sameSite ?? "Lax";
  const path = options.path ?? "/";
  const keyPromise = importHmacKey(options.secret);

  async function sign(payload: T, nowSeconds = Math.floor(Date.now() / 1000)): Promise<string> {
    const body = toBase64Url(encoder.encode(JSON.stringify({ d: payload, exp: nowSeconds + maxAgeSeconds })));
    const key = await keyPromise;
    const sig = new Uint8Array(await crypto.subtle.sign("HMAC", key, encoder.encode(body)));
    return `${body}.${toBase64Url(sig)}`;
  }

  async function verify(token: string | null | undefined, nowSeconds = Math.floor(Date.now() / 1000)): Promise<T | null> {
    if (!token) return null;
    const dot = token.indexOf(".");
    if (dot <= 0 || dot !== token.lastIndexOf(".")) return null;
    const body = token.slice(0, dot);
    const sigBytes = fromBase64Url(token.slice(dot + 1));
    if (!sigBytes) return null;
    const key = await keyPromise;
    const expected = new Uint8Array(await crypto.subtle.sign("HMAC", key, encoder.encode(body)));
    if (!timingSafeEqual(sigBytes, expected)) return null;
    const raw = fromBase64Url(body);
    if (!raw) return null;
    try {
      const parsed = JSON.parse(decoder.decode(raw)) as { d?: T; exp?: number };
      if (typeof parsed.exp !== "number" || parsed.exp <= nowSeconds) return null;
      return parsed.d ?? null;
    } catch {
      return null;
    }
  }

  function parseCookieHeader(header: string | null | undefined): string | null {
    if (!header) return null;
    for (const part of header.split(";")) {
      const idx = part.indexOf("=");
      if (idx < 0) continue;
      if (part.slice(0, idx).trim() === cookieName) {
        return part.slice(idx + 1).trim();
      }
    }
    return null;
  }

  async function setCookieHeader(payload: T): Promise<string> {
    const token = await sign(payload);
    const flags = [
      `${cookieName}=${token}`,
      `Path=${path}`,
      `Max-Age=${maxAgeSeconds}`,
      "HttpOnly",
      `SameSite=${sameSite}`,
    ];
    if (secure) flags.push("Secure");
    return flags.join("; ");
  }

  function clearCookieHeader(): string {
    const flags = [`${cookieName}=`, `Path=${path}`, "Max-Age=0", "HttpOnly", `SameSite=${sameSite}`];
    if (secure) flags.push("Secure");
    return flags.join("; ");
  }

  return { cookieName, sign, verify, parseCookieHeader, setCookieHeader, clearCookieHeader };
}

export function createCsrf(secret: string) {
  const keyPromise = importHmacKey(secret);

  async function generate(sessionId: string): Promise<string> {
    const nonce = toBase64Url(crypto.getRandomValues(new Uint8Array(16)));
    const key = await keyPromise;
    const mac = new Uint8Array(await crypto.subtle.sign("HMAC", key, encoder.encode(`${sessionId}:${nonce}`)));
    return `${nonce}.${toBase64Url(mac)}`;
  }

  async function verify(sessionId: string, token: string | null | undefined): Promise<boolean> {
    if (!token) return false;
    const dot = token.indexOf(".");
    if (dot <= 0 || dot !== token.lastIndexOf(".")) return false;
    const nonce = token.slice(0, dot);
    const macBytes = fromBase64Url(token.slice(dot + 1));
    if (!macBytes) return false;
    const key = await keyPromise;
    const expected = new Uint8Array(await crypto.subtle.sign("HMAC", key, encoder.encode(`${sessionId}:${nonce}`)));
    return timingSafeEqual(macBytes, expected);
  }

  return { generate, verify };
}
