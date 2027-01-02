# `@tre/motion`

Opt a Tre route or layout into native CSS transitions.

```tsx
import "@tre/motion";

export default function Page() {
  return <main><a href="/notes">Open notebook</a></main>;
}
```

- Both same-origin documents must opt in for a cross-document view transition. Use a normal link where you want a browser-managed document transition. Tre partial navigation continues to update the current document.
- Add `data-tre-reveal` or `data-tre-parallax` to decorative content for scroll-driven motion. Dialogs and popovers use native entry CSS.
- The package adds no client JavaScript. Animation rules are enabled when the user has no reduced-motion preference. Browsers without the motion APIs keep normal navigation and visible content.
