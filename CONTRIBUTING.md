# Contributing to Tre

Clone with submodules. Use Rust and Bun on macOS or Linux and run
`./scripts/test-local.sh`. A disposable PostgreSQL database enables the
integration tests. See the [README](README.md) for the Tre Dots example.

Install [Gitleaks](https://github.com/gitleaks/gitleaks#installing) and Python 3
with your package manager, then enable the checked-in hooks.

```sh
git config --local core.hooksPath .githooks
```

The hooks reject ignored paths in commits and scan staged or pushed history for
secrets. Share the tested revision, operating system, I/O driver and a small
reproduction in pull requests. Keep local credentials, build outputs, logs and
personal configuration out of commits.

See the [code of conduct](CODE_OF_CONDUCT.md) and [security policy](SECURITY.md)
for private reports.
