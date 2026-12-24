# Tre UI

Tre UI packages the Bụi Tre primitives and CSS tokens for Tre's ahead-of-time TSX compiler. Tre Dots uses the same views as other Tre applications.

## Use a view

The Tre 0.2 CLI bundles a matching copy of the views and CSS. Import named views from `@tre/ui/ui.view.tsx` in a route or layout. Tre emits their HTML and styles with the page.

```tsx
import { Button, Field, Input } from "@tre/ui/ui.view.tsx";

export default function Page() {
  return (
    <form method="post" tre:enhance>
      <Field id="title" label="Title">
        <Input id="title" name="title" required={true} maxLength={80} />
      </Field>
      <Button type="submit">Save note</Button>
    </form>
  );
}
```

| View | Use |
| --- | --- |
| `AppShell` | Wrap a layout with the Tre type, focus and color defaults. Pass an `id` for the shell. |
| `Navigation` | Group links in a navigation landmark with a `label`. |
| `Button` | Native button with explicit `type` and optional `disabled`. |
| `Field` | Pair a `label` with the control's `id`. Put control and validation content inside. |
| `Input`, `Textarea` | Text controls. Use `describedBy` for help or error text and `invalid="true"` for errors. |
| `Card` | Group content under the heading identified by `labelledBy`. |
| `Table` | Provide a `caption` and native `thead` and `tbody` children. |
| `Dialog` | Supply an `id`, `title` and `closeLabel`. Open it with a button whose `commandfor` matches the `id` and whose `command` is `show-modal`. This uses the browser's dialog and focus behavior. |
| `Toast` | Render a status message. For announcements after an action, keep the status region mounted and update its content. |

Override the `--tre-ui-*` CSS custom properties to theme the primitives. To customize the TSX views themselves, copy `ui.view.tsx` and `ui.css` together into your route tree and import the local view with a relative path. The bundled import resolves to the version shipped with the CLI.
