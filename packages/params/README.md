# `@tre/params`

Define and normalize URL filters once for a Tre route. The same values drive PostgreSQL queries, native GET forms and links.

```ts
import { defineParams, int, list, oneOf, string } from "@tre/params";

const schema = defineParams({
  q: string("", { maxLength: 80 }),
  page: int(1, { min: 1, max: 100 }),
  sort: oneOf(["newest", "oldest"]),
  tag: list({ maxItems: 5 }),
});

export function get(ctx: { searchParams: readonly (readonly [string, string])[] }) {
  const filters = schema.parse(ctx.searchParams);
  return {
    filters,
    next: schema.href("/notes", filters, { page: filters.page + 1 }),
    hidden: schema.hiddenFields(filters, ["q", "page"]),
  };
}
```

`ctx.searchParams` preserves repeated names and their order, such as `?tag=ideas&tag=work`. Scalar codecs read the first value and the list codec deduplicates while preserving order. `href` omits defaults and normalizes page limits. Use ordered tuples with server-side handlers and `URLSearchParams` or query strings in environments with browser URL APIs.

A route-module schema can use a top-level `const` with built-in codecs and inline literal options. Use a local schema inside a handler when you need a custom codec or computed options.
