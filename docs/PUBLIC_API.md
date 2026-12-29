# Tre 1.0 public application contracts

The API freeze on the 1.0 release branch covers the package entry points in
[exports.json](api/exports.json) and the generated declarations in [api](api/).
This includes UI, Headless, Params, Live, Auth, Icons and Motion. The declaration
snapshot includes the core types referenced by the live client. Keep the
declared application surface compatible throughout 1.x.

- **Routes and data** use the generated PostgreSQL and SaaS starters. Keep
  nested layouts, dynamic routes, server loader/action context, URL state,
  native form submissions and accessible errors compatible. The native form
  contract includes a 422 validation response that preserves the draft and a
  303 redirect after a successful mutation.
- **CLI** preserves the documented commands for init, check, build, dev, serve,
  migrate, auth, doctor and bench. The generated starters and existing CLI and
  browser smoke tests exercise these entry points.
- **Live Regions** preserve the application-facing component, browser client
  declarations and live update behavior. Verify the delivery and cleanup
  contract with the Linux load test.
- **CSS and assets** preserve the published UI and Motion subpath imports.
  The compiler retains support for the existing UI source subpath.

Run `scripts/check-public-api.sh` to compile the declaration snapshot with
the pinned TypeScript compiler and check the package export maps. Type
changes, removed exports and renamed subpaths fail the check. Review
intentional changes against the application and browser tests before
regenerating with `scripts/check-public-api.sh --update`.

Rust crate SemVer, dev-only internals and runtime transport APIs have separate
review. HTTP/3 and `ctx.grpc` are pending integration gates. Compiler-private
representations such as manifest encodings require an explicit compatibility
decision before they become public contracts.
