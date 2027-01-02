# `@tre/icons`

Use built-in glyphs in Tre TSX. The compiler emits a single sprite in each composed route, with a symbol for each glyph the route and its layouts use.

```tsx
import { Icon } from "@tre/icons";

export default function Page() {
  return <button type="submit"><Icon name="search" size={16} /> Search notes</button>;
}
```

Icon names, sizes and accessible labels are literal props. Icons are decorative by default. Use `label` for a standalone image that carries meaning, and give icon-only controls their own accessible name.

The separate `defineIcons` helper still creates SVG strings for server-side rendering code with trusted custom definitions. Tre TSX sprites use the built-in glyphs and add no client script.
