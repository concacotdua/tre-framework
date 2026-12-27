# Tre 0.4.0 release draft

**Status**
Gióng 1.6.39 is pinned. Release verification runs on the locked commit.

Tre 0.4.0 ships a private PostgreSQL notebook in Tre Dots. Create an account
with `tre auth create`, sign in, apply several tag filters, page through
results and edit notes with ordinary links and forms.

- `@tre/auth` manages database-backed sessions and adds a session-bound CSRF
  field to compiled forms.
- `@tre/params` accepts route-level schemas and preserves repeated URL values.
- `@tre/icons` compiles the glyphs used by the route into one SVG sprite.
- `@tre/motion` provides native CSS transitions and respects reduced motion.
- Built-in fields retain drafts on HTTP 422. `tre doctor --no-js` checks the
  native route structure. `tre routes` lists route patterns and methods.
- Live Regions share HTTP stream buffers across subscribers and handle
  PostgreSQL listener reconnects with Tre's backoff and resync.

## Known limitations

The starter provisions accounts with a CLI command. Registration, password
recovery and identity providers are outside this starter. Browsers without
CSS View Transitions use ordinary document navigation. Continuous 24-hour
soak remains Community Verification.

## Release evidence
