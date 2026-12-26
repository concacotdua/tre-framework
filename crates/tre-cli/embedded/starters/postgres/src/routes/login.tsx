import type { SessionPolicy } from "@tre/auth";
import { Button, Card, Form } from "@tre/ui";

export const session: SessionPolicy = "login";

export default function Login(props: { error?: string }) {
  return (
    <main id="main-content" class="dots-main dots-auth" tabindex="-1">
      <div class="dots-intro">
        <div><h1>Tre Dots</h1><p>Sign in to open your private notebook.</p></div>
      </div>
      <Card title="Sign in">
        <Form native label="Sign in">
          {props.error && <p class="tre-ui-field-error" role="alert">{props.error}</p>}
          <label for="login-email">Email</label>
          <input id="login-email" class="tre-ui-control" name="email" type="email" autocomplete="username" maxlength="254" required />
          <label for="login-password">Password</label>
          <input id="login-password" class="tre-ui-control" name="password" type="password" autocomplete="current-password" required />
          <Button>Sign in</Button>
        </Form>
      </Card>
    </main>
  );
}
