# Tre Headless

Import from `@tre/headless` for native HTML primitives without a stylesheet.
`@tre/ui` adds the Bụi Tre theme and shares the compiler's form bindings.

| Primitive | Native behavior |
| --- | --- |
| Dialog | Native modal focus and close behavior with `commandfor` and `command="show-modal"`. Use a regular link or ConfirmAction for a fallback. |
| Popover | Use `popovertarget` on the trigger. Arrow keys and typeahead enhance the native top layer. |
| Form | Native POST with SSR recovery for 422. Field associates labels, draft values and errors. |
| Tabs | Use Tab with a real URL and set `current` from the route loader. Tre can enhance the navigation. |
| Toast | Render an explicit message or use an empty Toast with `ctx.flash("/path", "Saved.")`. It renders on the redirect target's next GET. Use an optional `duration` to auto-dismiss when JS is enabled. |
| ConfirmAction | Use a GET link to a full confirmation page. Point `dialogId` to an inline Dialog for clients with JavaScript. Only the confirmation form submits a mutation. |

Style `[data-state="invalid"]`, `[data-tre-pending]`, `[open]` and
`:popover-open` to represent state. Native selectors reflect dialog and
popover state even without JavaScript. Use the normal Tre region API for
keyed HTML swaps.

Flash is short-lived presentation text. Keep credentials and authorization
decisions out of it. Use event-driven state or read the database to confirm
the result of a write.
