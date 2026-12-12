# Contributing to Suar

Suar is self-hosted server monitoring written in Rust. Bug reports, fixes and suggestions are all welcome.

## Before you start

- Open an issue first for anything larger than a small fix.
- Scope: monitoring only. Remote shell, command execution, multiple users, a Docker requirement and a SPA are out (see [docs/spec.md](docs/spec.md)).
- Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## Set up and check

Needs Rust 1.94 or newer.

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

More on static builds and the browser checks is in the [Development](https://github.com/Zxce3/suar/wiki/Development) wiki page.

## Rules that matter

- Keep the API and the agent report compatible.
- The public status page must not gain anything private.
- No inline event handlers, no CDN or external fonts, no Node build step.
- Never collect process lists, command lines or logs.
- Schema changes go in a new file in `migrations/`.

## Commits and pull requests

- Conventional commit messages (`feat:`, `fix:`, `docs:`…), one logical change each, with a body saying why.
- Sign off every commit: `git commit -s`.
- Open the pull request against `master`. CI must pass.
- AI-assisted changes are fine. You are responsible for reading and testing them.

By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md).
