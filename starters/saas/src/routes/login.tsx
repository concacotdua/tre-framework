import { createSessionCodec } from "@tre/auth";
import { Button, Card, Field, Form } from "@tre/ui";

export async function post(ctx: any) {
  const email = (ctx.form.all().email ?? "").trim().toLowerCase();
  if (!email.includes("@")) {
    return { status: 422, errors: { email: "Enter a valid work email." } };
  }
  const secret = process.env.TRE_SESSION_SECRET ?? "dev-only-secret-change-in-production";
  const sessions = createSessionCodec({ secret, secure: process.env.NODE_ENV === "production" });
  const cookie = await sessions.setCookieHeader({ email });
  return ctx.redirect("/", { headers: { "set-cookie": cookie } });
}

export default function LoginPage() {
  return (
    <div class="saas-auth">
      <Card title="Sign in to Tre SaaS">
        <Form>
          <Field name="email" label="Work email" required />
          <Button>Continue</Button>
        </Form>
      </Card>
    </div>
  );
}
