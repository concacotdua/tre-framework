import type { SessionPolicy } from "@tre/auth";

export const session: SessionPolicy = "logout";

export default function Logout() {
  return <main id="main-content"><a href="/login">Sign in</a></main>;
}
