# Tre 0.3 development ergonomics

## Native forms

Import the bundled views from `@tre/ui`. Older applications can still import
`@tre/ui/ui.view.tsx` and use `SmartForm` with explicit bindings.

```tsx
import { Button, Card, Field, Form } from "@tre/ui";

export default function NewNote() {
  return (
    <Card title="Write a note">
      <Form>
        <Field name="title" label="Title" required maxLength={80} />
        <Field name="body" label="Body" as="textarea" rows={3} />
        <Button>Save note</Button>
      </Form>
    </Card>
  );
}
```

A route handling that POST returns
`{ status: 422, errors: { title: "Enter a title." } }` for invalid
input. The server renders the draft from the submitted fields and associates
each error with its control. Use `error` for a form-wide message. A successful
write can return `ctx.redirect("/notes")` to send a 303. Drafts are
request-scoped. Use `preserveDraft={false}` for text that should not be echoed.

A titled Card generates an HTML heading and ID. A Form can inherit that
accessible name, use `label` for its own name, or reference an explicit heading
through `labelledBy`. A shorthand Field generates both the label association
and the control ID. In repeated content, use `<Form formKey={row.id}>` with
a stable, unique key so a draft stays with the right record after a reorder.

## Diagnostics

Run `tre doctor --no-js` in a starter. Pass a route directory to check another
project. The command compiles and checks server-rendered routes for click-only
links and controls or a same-route POST without an action. It exits nonzero
on findings. Browser tests with JavaScript disabled still verify validation,
redirects, and database persistence.

## Dogfooding

Tre Dots uses the new primitives for writing notes. The POST action describes
which fields are invalid. It can focus on validation and the PostgreSQL write
because the compiler and server wire up form state. The filter remains a
normal GET form. The starter still shows how to use explicit markup where the
page needs independent layout control.

## HTML-first and live views

Use [Tre Headless](../packages/headless/) to build native dialogs, popovers,
forms, tabs, flash notices and confirmations without the Bụi Tre stylesheet.
Composition, focus and native submission remain testable without JS. The
separate optional headless enhancer has a 1,500-byte compressed budget.

The [PostgreSQL live board](../examples/tre-live-board/) uses an SSR
LiveRegion with the Gióng NOTIFY listener and the optional browser updater.
Its [Linux harness](../bench/live-regions/) measures fan-out and descriptor
cleanup. Public regions must have a stable route and contain read-only HTML.
Keep personalized state and form controls outside the shared region.
