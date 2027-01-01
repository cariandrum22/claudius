# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- The variable expansion demo now runs `claudius secrets run` from any working
  directory. Build with `just build` or set `CLAUDIUS_BIN` to choose a binary.
- Use `just profile --pprof -- secrets run -- echo hello` to write a pprof
  protobuf report. The profiling script uses Cargo and jq from the development
  shell. It accepts `--flamegraph` as a deprecated alias and no longer searches
  for SVG files.

## [0.4.1] - 2027-01-01

### Changed

- Replaced `chrono` with `jiff` and `serde_yaml` with `yaml_serde` to remove
  the unmaintained `chrono` and `unsafe-libyaml` dependencies. Backup filenames
  still use local time and profiling filenames still use Unix seconds.

## [0.4.0] - 2027-01-01

### Added

- `claudius context sync --global --agent all` manages global instructions on Linux and macOS
  for Claude Code, Codex, Gemini, Antigravity and OpenCode. It preserves content
  outside the managed block and supports shared and agent-specific private rules
  where the target can be isolated. Use `--dry-run` to preview, `--backup` to
  keep a copy and `--check` to detect drift without writing.
- OpenCode v2 agent (`--agent opencode`): `config sync` writes shared MCP servers to
  `opencode.json` in the v2-native `mcp.servers` layout (project root or
  `$XDG_CONFIG_HOME/opencode/`, honoring `OPENCODE_CONFIG_DIR`) and deep-merges
  `opencode.settings.json`; same-named V1 flat `mcp.<name>` entries are replaced and other
  existing servers are preserved. Codex-style `startup_timeout_sec` / `tool_timeout_sec`
  (seconds) become `timeout.startup` / `timeout.execution` (milliseconds), with an explicit
  `timeout` phase taking precedence
- Skills render and sync for OpenCode into `.opencode/skills` / `~/.config/opencode/skills`,
  with `targets.opencode` overlays in canonical `skill.yaml`
- `context append` / `context install` use `AGENTS.md` for OpenCode; `config validate`,
  `config doctor`, and `config init` cover OpenCode sources
- Antigravity CLI agent (`--agent antigravity`): `config sync` writes shared MCP servers to
  `mcp_config.json` (`~/.gemini/config/` globally, `.agents/` per project) with `url` mapped to
  `serverUrl`, preserving servers and keys Claudius does not manage, and deep-merges
  `antigravity.settings.json` into `~/.gemini/antigravity-cli/settings.json` in global mode;
  files that are not plain JSON (comments or trailing commas) are refused rather than rewritten
- Skills, custom agents (`agents/antigravity/`), and `AGENTS.md` context for Antigravity, using
  `.agents/skills` / `.agents/agents` per project and `~/.gemini/config/skills` /
  `~/.gemini/config/agents` globally; `config validate`, `config doctor`, and `config init`
  cover Antigravity sources

### Changed

- Building from source now requires Rust 1.101.0 or newer.
- Since v0.3.0, `serde_json` moved from 1.0.151 to 1.0.158 and the Nix
  `nixpkgs` input moved from `624af665` to `0a961f2b`. See
  [#189](https://github.com/cariandrum22/claudius/pull/189) for the toolchain
  and dependency refresh.

### Deprecated

- `--agent gemini`: Google retired Gemini CLI for consumer accounts on 2026-06-18 in favor of
  Antigravity CLI. The Gemini target keeps working for Gemini Code Assist Standard/Enterprise
  and paid API key users; migrate to `--agent antigravity`

## [0.3.0] - 2026-08-04

### Added

- `claudius config migrate` provides conservative, idempotent migrations for
  documented Claude Code and Codex setting replacements, with dry-run diffs
  and automatic backups
- `claudius config migrate` now applies documented Codex key renames to managed defaults while leaving ambiguous approval-policy changes for explicit administrator review
- Configuration validation diagnostics now carry info, warning, or error severity, with documented Claude Code scope checks available through `config validate --scope`

### Changed

- Configuration validation now preserves unknown future settings and focuses
  diagnostics on documented deprecations, typos, and scope restrictions
- Raised the minimum supported Rust version and reproducible Nix toolchain to Rust 1.97.1
- Updated all Cargo dependencies, including `serial_test` 4.0
- CPU profiling now writes pprof-compatible protobuf reports instead of SVG flamegraphs, removing a vulnerable transitive XML parser while preserving portable profile analysis
- Configuration migrations now use same-directory atomic replacement, preserve file modes and source symlinks, and never overwrite an existing timestamped backup

### Fixed

- Configuration validation dispatches by the source file name instead of
  matching substrings in the full path, avoiding host-path-dependent schema
  selection
- Bootstrap and documentation examples now use current Claude Code settings
  and Codex notification command syntax

## [0.2.4] - 2026-05-06

### Fixed

- Codex skill rendering no longer infers `allow_implicit_invocation: false` from legacy Claude metadata or canonical `invocation`, so rendered skills stay discoverable unless `allow-implicit-invocation: false` is set explicitly
- Deprecated Codex override migration now preserves explicit hidden-skill intent by translating legacy `disable-model-invocation: true` into canonical `allow-implicit-invocation: false`

## [0.2.3] - 2026-05-05

### Fixed

- Skill sync now restores write permission on Claudius-managed files before overwriting them, so repeated syncs no longer fail on read-only managed targets
- `claudius config doctor` now inspects rendered skill targets instead of raw source trees when checking deployed skill state, avoiding false stale warnings for canonical multi-agent skills

## [0.2.2] - 2026-05-05

### Changed

- Context install documentation, CLI help, and status messages now consistently describe managed rule reference sections instead of legacy include-style directives

### Fixed

- Gemini sync now normalizes shared MCP server definitions before writing `settings.json`, translating `autoApprove` into `trust` when possible and dropping Gemini-incompatible keys such as `disabled`
- `claudius config validate --agent gemini` now inspects shared `mcpServers.json` for Gemini-incompatible MCP server fields before sync

## [0.2.1] - 2026-05-04

### Fixed

- Nix flake package metadata now tracks the crate release version so output/store path names match the shipped `claudius` binary version

## [0.2.0] - 2026-05-04

### Added

- Canonical multi-agent skill rendering with `skill.yaml` plus shared `instructions.md` as the portable source of truth
- New skill workflows: `claudius skills validate`, `claudius skills render`, and `claudius skills migrate`
- Canonical per-agent body overrides via `targets/<agent>.md`, alongside existing prepend/append fragments
- Stronger doctor and validation guidance for deprecated full override trees and metadata leakage across agent targets

### Changed

- Skill sync now renders agent-native artifacts for Claude, Claude Code, Codex, and Gemini instead of behaving as a copy-only engine
- Bootstrap templates, documentation, and integration coverage now reflect the canonical skill format and migration path
- Deprecated `skills/<agent>/<skill>/SKILL.md` full overrides remain supported as an escape hatch, but now emit explicit migration guidance

### Fixed

- Codex skill rendering now drops Claude-only metadata by construction while preserving documented Codex-specific overlays
- Deprecated full override trees can now be migrated into canonical target overlays without losing agent-specific instructions

## [0.1.2] - 2026-04-30

### Added

- `claudius config doctor` to audit managed, best-effort, legacy, and unmanaged configuration surfaces
- Agent-specific asset sync and validation for Claude Code, Codex, and Gemini, including Gemini system/system-defaults targets and Codex admin TOML targets
- Configurable 1Password auth modes for `claudius secrets run`, including service-account support for headless environments

### Changed

- Skills sync now merges shared skills, agent-specific overrides, and legacy `commands/*.md` sources with safe prune behavior
- Codex skills now default to the official `.agents/skills` target; `.codex/skills` is now an optional compatibility copy and `--enable-codex-skills` is deprecated
- CI workflows, Nix inputs, Rust toolchain metadata, and dependency baselines were refreshed to current supported versions

### Fixed

- Pruning only removes Claudius-managed synced assets instead of touching unrelated files in target directories
- Validation, bootstrap output, and documentation were aligned with the current managed agent surfaces and 1Password configuration model

## [0.1.1] - 2026-01-12

### Added

- Codex: optional global sync for admin files `requirements.toml` (`--codex-requirements`) and `managed_config.toml` (`--codex-managed-config`)
- Gemini: optional global sync to the system settings file (`--gemini-system`)
- `codex.managed_config.toml` template + validation support

### Changed

- Context files standardized on `CLAUDE.md` (Claude/Claude Code) and `AGENTS.md` (Codex/Gemini)

### Fixed

- macOS: reduce repeated Touch ID prompts during `claudius secrets run` when resolving `op://...` secrets via 1Password CLI

## [0.1.0] - 2025-07-23

### Added

#### Core Features

- Multi-agent configuration management for Claude, Codex, and Gemini
- MCP (Model Context Protocol) server synchronization
- Project-local and global configuration modes
- Context file templates (CLAUDE.md, CODEX.md, GEMINI.md, AGENTS.md)
- Custom slash command management
- Rule-based context file generation

#### Secret Management

- 1Password CLI integration with op:// reference support
- DAG-based variable expansion for nested environment variables
- Circular dependency detection
- Secure command execution with automatic secret resolution
- Support for both bare and delimited op:// syntax

#### Commands

- `init` - Bootstrap configuration with sensible defaults
- `sync` - Synchronize configurations to target files
- `append-context` - Add rules to context files
- `install-context` - Install rules with reference directives
- `run` - Execute commands with resolved secrets

#### Developer Experience

- Comprehensive test coverage (150+ tests)
- Nix flake support for reproducible builds
- Pre-commit hooks for code quality
- Just command runner integration
- Linux and macOS support (Unix-like systems)

#### Configuration

- TOML-based application configuration
- JSON support for MCP servers and settings
- Skills and rules support
- XDG Base Directory compliance

### Notes

- Initial release developed as an AI-agent-driven development experiment
- Significant portions of the codebase generated by Claude Code
- No copyright claimed on AI-generated content

[Unreleased]: https://github.com/cariandrum22/claudius/compare/v0.4.1...HEAD
[0.4.1]: https://github.com/cariandrum22/claudius/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/cariandrum22/claudius/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/cariandrum22/claudius/compare/v0.2.4...v0.3.0
[0.2.4]: https://github.com/cariandrum22/claudius/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/cariandrum22/claudius/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/cariandrum22/claudius/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/cariandrum22/claudius/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/cariandrum22/claudius/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/cariandrum22/claudius/releases/tag/v0.1.2
[0.1.1]: https://github.com/cariandrum22/claudius/releases/tag/v0.1.1
[0.1.0]: https://github.com/cariandrum22/claudius/releases/tag/v0.1.0
