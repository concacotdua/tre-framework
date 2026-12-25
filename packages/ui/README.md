# Tre UI

Tre UI packages the Bụi Tre primitives and CSS tokens for Tre's ahead-of-time TSX compiler. Tre Dots uses the same views as other Tre applications.

## Use a view

The Tre CLI bundles a matching copy of the views and CSS. Import named views from `@tre/ui` in a route or layout. Tre emits their HTML and styles with the page.

```tsx
import { Button, Card, Field, Form } from "@tre/ui";

export default function Page() {
  return (
    <Card title="Write a note">
      <Form>
        <Field name="title" label="Title" required maxLength={80} />
        <Button>Save note</Button>
      </Form>
    </Card>
  );
}
```

| View | Use |
| --- | --- |
| `AppShell` | Wrap a layout with the Tre type, focus and color defaults. Pass an `id` for the shell. |
| `Navigation` | Group links in a navigation landmark with a `label`. |
| `Button` | Defaults to submit inside `Form` and button outside it. Use `type` to override and `disabled` for a disabled control. |
| `Field` | Pass `name` and `label` for a generated control. Set `as="textarea"` for multiline text, or pair an explicit label and control using `id` and children. |
| `Input`, `Textarea` | Text controls. Use `describedBy` for help or error text and `invalid="true"` for errors. |
| `Card` | Provide `title` for a generated heading or `labelledBy` to connect your own heading. |
| `DataTable` | Render a labelled native table. Pass `thead` and `tbody` from the route loader, with URL-based controls for filtering, sorting and paging. |
| `Dialog` | Supply an `id`, `title` and `closeLabel`. Open it with a button whose `commandfor` matches the `id` and whose `command` is `show-modal`. This uses the browser's dialog and focus behavior. |
| `Form` | POST to the current route by default. A 422 response restores submitted text and renders the errors returned by the action. |
| `SmartForm` | Compatibility view for existing apps that bind labels, drafts and validation state explicitly. |

Override the `--tre-ui-*` CSS custom properties to theme the primitives. To customize the TSX views themselves, copy `ui.view.tsx` and `ui.css` together into your route tree and import the local view with a relative path. The bundled import resolves to the version shipped with the CLI.

Tre Dots uses **DataTable** with a parameterized PostgreSQL loader and **Form** with an insert handler. A failed validation responds with HTTP 422 and returns `errors` keyed by field name. Tre restores the submitted text and marks the affected fields. A successful write redirects to the notebook. [Tre Dots routes](../../starters/postgres/src/routes/notes/)
