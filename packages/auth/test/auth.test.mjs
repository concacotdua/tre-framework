import test from "node:test";
import assert from "node:assert/strict";
import { createSessionCodec, createCsrf } from "../index.ts";

const SECRET = "test-only-tre-session-secret-key-32bytes";

test("session codec signs, verifies, rejects tampering and expiry", async () => {
  const session = createSessionCodec({ secret: SECRET, maxAgeSeconds: 60 });
  const token = await session.sign({ userId: "u_42", role: "admin" }, 1000);

  const valid = await session.verify(token, 1030);
  assert.deepEqual(valid, { userId: "u_42", role: "admin" });

  assert.equal(await session.verify(token, 1061), null);
  assert.equal(await session.verify(`${token}x`, 1030), null);

  const header = await session.setCookieHeader({ userId: "u_42", role: "admin" });
  assert.match(header, /HttpOnly/);
  assert.match(header, /SameSite=Lax/);
  assert.match(header, /Secure/);
});

test("csrf generates and verifies session-bound tokens", async () => {
  const csrf = createCsrf(SECRET);
  const token = await csrf.generate("sess_1");
  assert.equal(await csrf.verify("sess_1", token), true);
  assert.equal(await csrf.verify("sess_2", token), false);
  assert.equal(await csrf.verify("sess_1", "bad.token"), false);
});
