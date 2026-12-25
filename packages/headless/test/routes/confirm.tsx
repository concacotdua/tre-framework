import { Button, Field, Form, Toast } from "@tre/headless";

export async function post(ctx) {
  if (!ctx.form.all().title.trim()) {
    return { status: 422, errors: { title: "Enter a title." } };
  }
  return ctx.flash("/confirm", "Saved.");
}

export default function Confirm() {
  return <main>
    <h1>Confirm settings</h1>
    <Toast />
    <p>Review the title before saving.</p>
    <Form label="Submit settings">
      <Field name="title" label="Title" required />
      <Button>Save settings</Button>
    </Form>
  </main>;
}
