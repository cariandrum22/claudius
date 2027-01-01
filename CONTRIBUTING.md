# Contributing to Claudius

Search the issue tracker before opening a bug report or feature request. Use
the matching form and provide a minimal example with secrets removed. Follow
[the security policy](SECURITY.md) for vulnerability reports.

## Development

Branch from `main`. Keep the change focused and include tests for behavior
changes. Enter `nix develop` to install the pinned tools and Git hooks. Re-enter
after changing the flake or its inputs. The generated `.pre-commit-config.yaml`
is a local symlink. Edit [the hooks](nix/hooks.nix) instead.

| Command           | Purpose                                                           |
| ----------------- | ----------------------------------------------------------------- |
| `just fmt`        | Apply rustfmt, nixfmt, shfmt, Taplo, Prettier and Just formatting |
| `just lint`       | Check tracked files without rewriting them                        |
| `just check`      | Run lint and locked workspace tests with all features             |
| `nix flake check` | Run the sandboxed checks without downloading crates               |

The pre-commit hook checks staged files. Rust changes also trigger workspace
checks, including Clippy and rustdoc with warnings treated as errors. The
sandbox runs the checks that need no crate registry. For Rust-only work with
rustup, run `scripts/cargo-fmt-check.sh`, `cargo lint` and
`cargo test --workspace --all-features --locked`.

## Commits and pull requests

GPG-sign commits with `git commit -S`. Use Conventional Commits for both commit
subjects and PR titles. For example, `fix(config): preserve local settings`.
Choose a type and optional scope from [the Commitlint rules](commitlint.config.cjs).
Keep the subject within 100 characters, including GitHub's `(#123)` and its preceding space suffix on
PR titles. Separate the body with a blank line and wrap prose at 100 characters.

The commit-msg hook checks the message and pre-push checks new commits.
The PR workflow checks each non-merge commit and the title, including edits.
Fill out the PR template with the problem, verification results and risks.
Update the documentation and [changelog](CHANGELOG.md) for user-visible changes.

[CI - Rust](.github/workflows/ci.yml) includes [lint](.github/workflows/lint.yml),
Linux and macOS tests and builds, coverage, dependency audits and Nix checks.
Both CI Status Check and [Dependency Review](.github/workflows/dependency-review.yml)
must pass before merge. Maintainers can follow the [release runbook](docs/runbooks/release.md).
