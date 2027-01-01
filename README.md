# Claudius

[![CI - Rust](https://github.com/cariandrum22/claudius/actions/workflows/ci.yml/badge.svg)](https://github.com/cariandrum22/claudius/actions/workflows/ci.yml)
[![Security Audit](https://github.com/cariandrum22/claudius/actions/workflows/security.yml/badge.svg)](https://github.com/cariandrum22/claudius/actions/workflows/security.yml)
[![Release](https://img.shields.io/github/v/release/cariandrum22/claudius?sort=semver)](https://github.com/cariandrum22/claudius/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

Multi-agent configuration management tool for AI assistants

## Overview

Claudius is a configuration management tool for file-based AI agent surfaces. It actively manages Claude Code, Codex, Antigravity CLI, OpenCode v2, and Gemini CLI (deprecated) configurations, and retains legacy / best-effort support for Claude Desktop's JSON MCP target. It provides a structured approach to managing MCP (Model Context Protocol) servers, agent-specific settings, skills, and project-specific context instructions.

## Key Features

- 🔄 **Configuration Synchronization** - Sync MCP servers, settings, and skills
- 📁 **Multi-Project Support** - Project-local and global configurations
- 📝 **Agent Context Files** - Manage CLAUDE.md, GEMINI.md, and AGENTS.md instructions
- 🛡️ **Safe Operations** - Dry-run mode and optional backups
- 🔐 **Secret Management** - Integration with 1Password for secure credentials
- 🔗 **Variable Expansion** - DAG-based nested environment variable resolution
- 🤖 **Multi-Agent Support** - Configure Claude Code, Codex, Antigravity CLI, OpenCode v2, Gemini CLI (deprecated) and legacy Claude Desktop MCP
- 🚀 **Fast & Reliable** - Written in Rust for performance and safety
- 🐧 **Linux and macOS** - Designed for Unix-like operating systems

## Installation

### Using Cargo (from Git)

```bash
cargo install --git https://github.com/cariandrum22/claudius
```

### Using Nix Flake

```bash
# Run directly
nix run github:cariandrum22/claudius

# Install to system
nix profile install github:cariandrum22/claudius
```

### Using Home Manager

Add claudius to your home-manager configuration:

```nix
# flake.nix
{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    home-manager.url = "github:nix-community/home-manager";
    claudius.url = "github:cariandrum22/claudius";
  };

  outputs = { nixpkgs, home-manager, claudius, ... }:
    let
      system = "x86_64-linux";  # or "aarch64-darwin" for ARM Mac
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      homeConfigurations."your-username" = home-manager.lib.homeManagerConfiguration {
        inherit pkgs;

        extraSpecialArgs = {
          inherit claudius;
        };

        modules = [ ./home.nix ];
      };
    };
}
```

In your `home.nix`:

```nix
{ config, pkgs, claudius, ... }:

{
  home.packages = [
    claudius.packages.${pkgs.system}.default
  ];
}
```

Then apply the configuration:

```bash
home-manager switch --flake .#your-username
```

### Building from Source

```bash
git clone https://github.com/cariandrum22/claudius.git
cd claudius

# Using Nix development environment
nix develop
cargo build --release

# Install binary
cargo install --path .
```

## Prerequisites

- **Rust**: 1.101.0 or higher
- **Nix**: 2.19.0 or higher (optional, for development)
- **1Password CLI**: For secret management features (optional)

## Quick Start

Before running any subcommands, you can inspect the reorganized CLI surface:

```bash
claudius --list-commands
```

1. **Initialize configuration in your project directory.** This also creates
   project instructions (by default `CLAUDE.md` and an `AGENTS.md` symlink).
   Decline the overwrite prompt to keep existing instructions. Read the
   [reset warning](#claudius-config-init) before considering `--force`.

   ```bash
   claudius config init
   ```

2. **Edit configuration files:**
   - Edit `~/.config/claudius/mcpServers.json` to define your MCP servers
   - Edit `~/.config/claudius/claude.settings.json` to configure Claude/Claude Code settings
   - Edit `~/.config/claudius/codex.settings.toml` to configure Codex settings
   - (Optional) Edit `~/.config/claudius/codex.requirements.toml` for Codex admin-enforced constraints
   - (Optional) Edit `~/.config/claudius/codex.managed_config.toml` for Codex admin-managed defaults
   - Edit `~/.config/claudius/gemini.settings.json` to configure Gemini settings
   - (Optional) Edit `~/.config/claudius/gemini.system_defaults.json` for Gemini system defaults
   - For OpenCode v2, edit `~/.config/claudius/opencode.settings.json`
   - For Antigravity CLI, edit `~/.config/claudius/antigravity.settings.json` (global only) and add custom agents under `~/.config/claudius/agents/antigravity/`
   - Add skills to `~/.config/claudius/skills/` (preferred: one directory per skill with `skill.yaml` + `instructions.md`; legacy `SKILL.md` passthrough is still supported)
   - (Optional) Add Gemini commands to `~/.config/claudius/commands/gemini/*.toml`
   - (Optional) Add Gemini agents to `~/.config/claudius/agents/gemini/*.md`
   - (Optional) Add Claude Code subagents to `~/.config/claudius/agents/claude-code/*.md`
   - Add context rules to `~/.config/claudius/rules/`

3. **Sync configuration:**

   ```bash
   # Claude Code project files (.mcp.json and .claude/settings.json)
   claudius config sync --agent claude-code

   # To Claude Code global config
   claudius config sync --global --agent claude-code

   # Claude Desktop global sync remains available as a legacy / best-effort MCP target
   claudius config sync --global --agent claude

   # Sync only skills
   claudius skills sync
   ```

4. **Install context rules (optional):**

   ```bash
   # Install the rule created by config init
   claudius context install example

   # Or install all available rules
   claudius context install --all
   ```

   For global instructions, set up the [context sync manifest](#claudius-context-sync)
   separately. Keep private rules outside Git and build inputs.

## Support Matrix

Claudius does not treat every target surface equally. Current support levels are:

| Surface             | Actively managed                                                                                                                                                                             | Best-effort / compatibility                                                              | Intentionally unmanaged                                                                                          |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| Claude Desktop      | Global `claude_desktop_config.json` MCP sync, project-local `.mcp.json` MCP sync                                                                                                             | Entire Claude Desktop target is legacy / best-effort                                     | Extensions, Connectors, and other UI-managed app surfaces                                                        |
| Claude Code         | Project, local, user, and managed MCP/settings files; `.claude/agents`; skills; context files                                                                                                | Legacy `settings.json` source alias                                                      | Slash commands in `.claude/commands`; non-file-based product features                                            |
| Codex               | User and admin TOML config files; context files; skills via `.agents/skills`                                                                                                                 | Optional compatibility copies to `.codex/skills`                                         | Cloud-managed enterprise policies, macOS MDM payloads, and other non-file-based product features                 |
| Antigravity CLI     | Shared `~/.gemini/config/mcp_config.json` and project `.agents/mcp_config.json` (MCP servers); global CLI `settings.json`; skills; `.agents/agents` / `~/.gemini/config/agents`; `AGENTS.md` | MCP servers and keys Claudius does not manage are preserved                              | Hooks, plugins, `rules/` directories, workflows, and project permission files under `~/.gemini/config/projects/` |
| Gemini (deprecated) | User, system, and system-default settings; `.gemini/commands`; `.gemini/agents`; skills; context files                                                                                       | OS-specific system path handling                                                         | Gemini extensions and custom sandbox profiles                                                                    |
| OpenCode (v2)       | Project `opencode.json` and global `opencode.json` (MCP servers + settings); skills via `.opencode/skills`; `AGENTS.md`                                                                      | Existing V1 flat `mcp.<name>` entries are preserved unless a synced server replaces them | `.opencode/agents`, `.opencode/commands`, plugins, and the terminal client's `cli.json`                          |

Prefer `--agent claude-code`, `--agent codex`, `--agent antigravity`, or `--agent opencode` for actively managed surfaces. Use `--agent claude` only when you specifically need the legacy Claude Desktop JSON target.

`--agent gemini` is deprecated. Google stopped serving Gemini CLI for consumer accounts
(free, Google AI Pro, and Ultra) on 2026-06-18 in favor of Antigravity CLI; it remains
available with Gemini Code Assist Standard/Enterprise licenses and paid API keys, so
Claudius keeps the Gemini target for now. Migrate to `--agent antigravity`.

## Command Reference

### Migrating from legacy `claudius sync`

Version 0.1 reorganized the CLI into domain-focused verbs. If you previously ran
`claudius sync`, use the following replacements:

- Project/local sync: `claudius config sync`
- Global sync: `claudius config sync --global`
- Skills only: `claudius skills sync`

Tip: `claudius --list-commands` prints the new layout along with the available
subcommands.

### `claudius config init`

Run `claudius config init` from the project that should receive instructions.
It creates missing source files in `$XDG_CONFIG_HOME/claudius` (default
`~/.config/claudius`) and initializes a pair of files in the **current directory**.
Initialization selects a primary filename from `[default].context-file`
or, when omitted, the default agent. It creates an empty primary file and
a link to it. If either file exists, answer **No** to preserve both.

| Selected filename                         | Primary file | Symlink     |
| ----------------------------------------- | ------------ | ----------- |
| `AGENTS.md`                               | `AGENTS.md`  | `CLAUDE.md` |
| `GEMINI.md`                               | `GEMINI.md`  | `AGENTS.md` |
| `CLAUDE.md`, any other name or no default | `CLAUDE.md`  | `AGENTS.md` |

Custom filenames fall back to the last row during initialization.

**Back up your files before using `--force`.** `claudius config init --force` resets the source templates and
deletes and recreates entire directories, including custom files in `skills/`,
`rules/`, `commands/gemini/`, `agents/gemini/`, `agents/claude-code/` and
`agents/antigravity/`. It also replaces the project instruction pair without
prompting or offering a backup. There is no dry run for initialization. Include
both the source directory and the project instruction files in your backup.

This creates:

- `mcpServers.json` with example filesystem MCP server
- `claude.settings.json` with default Claude/Claude Code settings and its legacy copy `settings.json`
- `codex.settings.toml` with default Codex settings
- `codex.requirements.toml` with default Codex requirements (admin-enforced)
- `codex.managed_config.toml` with default Codex managed defaults (admin-managed)
- `gemini.settings.json` with default Gemini settings
- `gemini.system_defaults.json` with default Gemini system defaults
- `opencode.settings.json` with an empty OpenCode v2 settings object
- `antigravity.settings.json` with an empty Antigravity CLI settings object
- `config.toml` with Claudius application settings (optional)
- `commands/gemini/` for Gemini custom commands
- `agents/gemini/` for Gemini custom agents
- `agents/claude-code/` for Claude Code subagents
- `agents/antigravity/` for Antigravity custom agents
- `skills/example/skill.yaml` - Example canonical skill metadata
- `skills/example/instructions.md` - Example canonical skill instructions
- `rules/example.md` - Example context file rule template

### `claudius config sync`

Claudius selects targets in this order for both project and global sync.

1. With `--agent`, sync only the named agent, overriding any default.
2. Without `--agent`, a configured `[default].agent` in `config.toml` selects
   only that agent, including for `config sync --global`.
3. With both `--agent` and `[default].agent` unset, project-local sync uses
   `claude` (legacy Claude Desktop). In this case `config sync --global`
   detects all agents with source settings, provided there are no custom
   source or target paths, scopes or agent-specific system options.

Path overrides include `CLAUDIUS_CONFIG` and `TARGET_CONFIG_PATH`. Detection
covers Claude Desktop, Codex, Gemini, OpenCode and Antigravity. For Claude Code
settings, select `--agent claude-code` or configure it as the default.

Preview the selected targets with `--dry-run` before applying changes.

When present, Claudius also syncs Gemini custom commands, Gemini custom agents, Claude Code subagents, and Antigravity custom agents.
Claude Desktop sync is retained as a legacy / best-effort path for JSON-based workflows. Claudius does not manage Claude Desktop Extensions or Connectors.
Deprecated full override skill directories under `skills/<agent>/<skill>/` still sync for
Claude Code and Gemini compatibility, but Claudius emits migration warnings during sync and
recommends `claudius skills migrate`.
Codex surfaces the same warning via `claudius skills sync --agent codex`.

**Project-local mode (default):**

- Claude (`--agent claude`, legacy / best-effort Desktop-compatible target): MCP servers → `./.mcp.json`
- Claude Code (`--agent claude-code`):
  - Project scope (default / `--scope project`): MCP servers → `./.mcp.json`, settings → `./.claude/settings.json`
  - Local scope (`--scope local`): MCP servers → `~/.claude.json` (per-project), settings → `./.claude/settings.local.json`
- Codex (`--agent codex`): settings + MCP servers → `./.codex/config.toml`
- Gemini (`--agent gemini`): settings + MCP servers → `./.gemini/settings.json`
- OpenCode (`--agent opencode`): settings + MCP servers → `./opencode.json`
- Antigravity (`--agent antigravity`): MCP servers → `./.agents/mcp_config.json`, skills → `./.agents/skills/`, agents → `./.agents/agents/` (Antigravity has no project CLI settings file)

**Global mode (`--global`):**

- Claude Desktop (`--agent claude`, legacy / best-effort): `$XDG_CONFIG_HOME/Claude/claude_desktop_config.json` (macOS: `~/Library/Application Support/Claude/claude_desktop_config.json`, Windows: `%APPDATA%\\Claude\\claude_desktop_config.json`)
- Claude Code (`--agent claude-code`):
  - User scope (default / `--scope user`): MCP servers → `~/.claude.json`, settings → `~/.claude/settings.json`
  - Managed scope (`--scope managed`): MCP servers → `managed-mcp.json`, settings → `managed-settings.json` (system directories)
- Codex (`--agent codex`):
  - User config: `~/.codex/config.toml`
  - (Optional) Admin-enforced: `/etc/codex/requirements.toml` (`--codex-requirements`)
  - (Optional) Managed defaults: `/etc/codex/managed_config.toml` (`--codex-managed-config`)
- Gemini (`--agent gemini`):
  - User settings: `~/.gemini/settings.json`
  - System settings: `/etc/gemini-cli/settings.json` (`--gemini-system`, path varies by OS)
  - System defaults: `/etc/gemini-cli/system-defaults.json` (`--gemini-system-defaults`, path varies by OS)
- OpenCode (`--agent opencode`): `$OPENCODE_CONFIG_DIR/opencode.json`, else `$XDG_CONFIG_HOME/opencode/opencode.json` (default `~/.config/opencode/opencode.json`, also on macOS)
- Antigravity (`--agent antigravity`): MCP servers → `~/.gemini/config/mcp_config.json`, settings → `~/.gemini/antigravity-cli/settings.json`, skills → `~/.gemini/config/skills/`, agents → `~/.gemini/config/agents/` (shared with Antigravity 2.0 and the IDE)

**OpenCode v2 MCP mapping:** shared `mcpServers.json` entries are written in the
OpenCode v2 native layout under `mcp.servers.<name>`:

| `mcpServers.json`                   | `opencode.json` (`mcp.servers.<name>`)         |
| ----------------------------------- | ---------------------------------------------- |
| `command` + `args`                  | `type: "local"`, `command: [command, ...args]` |
| `env`                               | `environment`                                  |
| `url` + `headers`                   | `type: "remote"`, `url`, `headers`             |
| `enabled: false` / `disabled: true` | `disabled: true`                               |
| `timeout` (milliseconds)            | `timeout: {catalog, execution}`                |
| `startup_timeout_sec` (seconds)     | `timeout.startup` (milliseconds)               |
| `tool_timeout_sec` (seconds)        | `timeout.execution` (milliseconds)             |
| `oauth` (`clientId`, …)             | `oauth` (`client_id`, …)                       |
| `cwd`, `codemode`, `protocol`       | passed through unchanged                       |

Second-based values are rounded to whole milliseconds. A phase that `timeout` already
sets wins over the matching seconds field, which is then ignored with a warning; Codex
output keeps the seconds fields unchanged. Other fields (for example `autoApprove`) are
dropped with a warning. Servers that already exist under `mcp.servers` but not in
`mcpServers.json` are preserved. A V1 flat entry `mcp.<name>` is removed only when a
synced server with the same name replaces it. `opencode.settings.json` is deep-merged
into `opencode.json` as-is, so write it in the OpenCode v2 format (for example
`permissions` as a rule array).

**Antigravity MCP mapping:** shared `mcpServers.json` entries are written to
`mcp_config.json` under `mcpServers.<name>`:

| `mcpServers.json`                                                | `mcp_config.json` (`mcpServers.<name>`)                                           |
| ---------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `command` + `args` + `env`                                       | `command`, `args`, `env`                                                          |
| `url` (or `serverUrl`) + `headers`                               | `serverUrl`, `headers` (the Antigravity MCP reference documents only `serverUrl`) |
| `enabled: false` / `disabled: true`                              | `disabled: true`                                                                  |
| `cwd` (stdio only), `disabledTools`, `authProviderType`, `oauth` | passed through unchanged                                                          |

Other fields (for example Gemini `trust`, `timeout`, or Codex `startup_timeout_sec`) are
dropped with a warning; Antigravity approves MCP tools through `permissions` rules such as
`mcp(server/tool)` instead. Synced servers replace same-named entries, while servers and
keys Claudius does not manage (for example ones added with `agy mcp add`) are preserved.
Claudius refuses to rewrite an existing `mcp_config.json` or `settings.json` that is not
plain JSON (Antigravity also accepts comments and trailing commas), so such files are never
silently reformatted. `antigravity.settings.json` is deep-merged into
`~/.gemini/antigravity-cli/settings.json` in global mode only. Project skills go to
`.agents/skills/`, the same directory Codex uses by default; sync only one of the two agents
there with `--prune`, because they share a managed-files manifest.

```bash
# Basic sync to project-local files
claudius config sync

# Preview the configured default, or detected targets when no agent is configured
claudius config sync --global --dry-run

# Preview changes without writing
claudius config sync --dry-run

# Preview config and auxiliary file deletions
claudius config sync --dry-run --prune

# Create backup before syncing
claudius config sync --backup

# Remove stale assets previously deployed for the selected agent
claudius config sync --agent claude-code --prune

# Use custom configuration paths
claudius config sync --config /path/to/servers.json --target-config /path/to/target.json

# Use specific agent
claudius config sync --agent claude-code
claudius config sync --agent codex
claudius config sync --agent gemini
claudius config sync --agent opencode
claudius config sync --agent antigravity

# Claude Code scope selection
claudius config sync --agent claude-code --scope managed
claudius config sync --agent claude-code --scope local

# Codex admin-managed files (system-wide)
claudius config sync --global --agent codex --codex-requirements --codex-managed-config

# Gemini system settings (system-wide)
claudius config sync --global --agent gemini --gemini-system

# Gemini system defaults (system-wide)
claudius config sync --global --agent gemini --gemini-system-defaults
```

### `claudius config validate`

Validate configuration source files without writing anything.

This command validates MCP servers, agent settings, skills, Gemini custom
commands, Gemini custom agents and Claude Code subagents. Diagnostics carry
`info`, `warning`, or `error` severity. `--strict` fails on warnings and errors,
but informational migration guidance remains non-blocking.

```bash
# Validate sources for the configured default agent, or all agents if unset
claudius config validate

# Validate only a specific agent
claudius config validate --agent claude-code
claudius config validate --agent codex
claudius config validate --agent gemini

# Check only vendor-documented Claude Code scope restrictions
claudius config validate --agent claude-code --scope project

# Fail on warnings and errors (not info)
claudius config validate --strict
```

### `claudius config doctor`

Inspect Claudius configuration health across source files and deployed targets.

This command highlights:

- `supported` managed surfaces currently in use
- `best-effort` legacy compatibility targets such as Claude Desktop JSON sync
- `legacy` source layouts such as `settings.json` and `commands/*.md`
- `unmanaged` surfaces such as Gemini extensions
- `legacy` Codex compatibility skill targets
- stale deployed assets tracked by Claudius manifests

```bash
# Inspect the current project-local deployment context
claudius config doctor

# Focus on a single agent surface
claudius config doctor --agent gemini

# Inspect global deployment targets under $HOME
claudius config doctor --global
```

### `claudius config migrate`

Migrate deprecated agent settings in Claudius source files to their documented
successors. The command is intentionally conservative: it only applies
transformations whose semantics are documented by the agent vendors, never
touches unknown fields, and re-running it on migrated files reports nothing to
do.

Current rules:

- Claude / Claude Code (`claude.settings.json` or legacy `settings.json`):
  - `includeCoAuthoredBy` → `attribution` block
  - add the official `$schema` reference when missing
- Codex (`codex.settings.toml`, comments preserved):
  - `background_terminal_timeout` → `background_terminal_max_timeout`
  - `experimental_instructions_file` → `model_instructions_file`
- Codex (`codex.requirements.toml`, comments preserved):
  - remove deprecated `"on-failure"` from `allowed_approval_policies`
- Codex managed defaults (`codex.managed_config.toml` or legacy
  `managed_config.toml`, comments preserved):
  - apply the same documented key renames as `codex.settings.toml`
  - report `approval_policy = "on-failure"` for manual resolution

Legacy `managed_config.toml` content is migrated in place, but the file itself
is not renamed automatically. Rename it to `codex.managed_config.toml` after
reviewing the migration.

Deprecated settings without a documented mechanical translation (for example
`shell_environment_policy.exclude` / `include_only` → `filters`) are reported
by `claudius config validate` but never rewritten automatically.

A collision-safe timestamped backup is created next to every file before an
atomic replacement. File permissions and source symlinks are preserved.

```bash
# Preview all pending migrations as unified diffs
claudius config migrate --dry-run

# Migrate all available source files
claudius config migrate

# Migrate only the Codex source files
claudius config migrate --agent codex
```

### `claudius skills sync`

Synchronize skills into the selected agent's skills directory.
Deprecated full override directories under `skills/<agent>/<skill>/` still deploy for
compatibility, but Claudius warns on every sync and recommends canonical target overlays
in `skill.yaml`. Use `claudius skills migrate` to convert supported overrides automatically.

```bash
# Sync skills to project-local .claude/skills/ (default: Claude)
claudius skills sync

# Sync skills to project-local .gemini/skills/
claudius skills sync --agent gemini

# Sync skills to global ~/.claude/skills/
claudius skills sync --global

# Sync skills to global ~/.gemini/skills/
claudius skills sync --global --agent gemini

# Sync skills to project-local .opencode/skills/ (global: ~/.config/opencode/skills/)
claudius skills sync --agent opencode

# Sync skills to project-local .agents/skills/ (global: ~/.gemini/config/skills/)
claudius skills sync --agent antigravity

# Preview skill changes and stale-file removals
claudius skills sync --dry-run --prune

# Remove stale deployed skill files that Claudius previously published
claudius skills sync --prune

# Codex skills use the official .agents/skills target by default.
# Target selection is driven by ~/.config/claudius/config.toml:
#
# [codex]
# skill-target = "auto"   # auto | agents | both | codex
#
# `auto` publishes to .agents/skills. Use `both` only for compatibility.
claudius skills sync --agent codex
```

### `claudius skills validate`

Validate canonical and legacy skills without deploying them.

This command loads shared, legacy, and agent-specific skill sources, validates
canonical `skill.yaml` definitions, renders the selected agent view, and warns
about deprecated override directories or metadata that will be dropped.

```bash
# Validate every supported render target
claudius skills validate

# Validate only the Codex view
claudius skills validate --agent codex

# Treat warnings as errors
claudius skills validate --strict
```

### `claudius skills migrate`

Convert deprecated full override directories under `skills/<agent>/<skill>/` into canonical
shared skill targets.

Claudius updates `skills/<skill>/skill.yaml`, writes `targets/<agent>.md` when the old body
differs from the shared instructions, and then removes the deprecated override directory.
The command is intentionally conservative: shared skills must already be canonical, extra
override resources are rejected, and conflicting canonical target body files must be resolved
manually first.

```bash
# Migrate every deprecated override tree
claudius skills migrate

# Migrate only Claude Code overrides
claudius skills migrate --agent claude-code

# Preview the migration without changing files
claudius skills migrate --dry-run
```

### `claudius skills render`

Render skills for an agent into an output directory without touching native
agent locations.

```bash
# Inspect rendered Claude Code skills
claudius skills render --agent claude-code --output /tmp/claude-skills

# Render Codex skills and prune stale generated files in the output directory
claudius skills render --agent codex --output /tmp/codex-skills --prune
```

### `claudius context sync`

Manage an ordered set of global instructions independently of `config sync`.
Create `$XDG_CONFIG_HOME/claudius/global_context.toml` (default
`~/.config/claudius/global_context.toml`) and the corresponding UTF-8 files
`rules/review.md` and `rules/testing.md`:

```toml
rules = ["review", "testing"]
```

List each rule once, without its extension. Names accept ASCII letters, digits,
hyphens and underscores. Only listed public rules are included. A linked public
directory is supported. Mutable public files must stay under its resolved
root and have only one hard link. Immutable Nix store rules are also supported.

```bash
claudius context sync --global --agent all --dry-run
claudius context sync --global --agent all --backup
claudius context sync --global --agent all --check
claudius context sync --global --agent codex
```

Both preview modes report pending targets without writing or printing rule text.
`--check` returns 0 when current, 1 for drift and 2 for sync errors. An unchanged
apply reports `changed=0` and preserves timestamps.

| Agent                          | Default global file                                                |
| ------------------------------ | ------------------------------------------------------------------ |
| `claude-code` (alias `claude`) | `~/.claude/CLAUDE.md`                                              |
| `codex`                        | `~/.codex/AGENTS.md`                                               |
| `gemini`                       | `~/.gemini/GEMINI.md`                                              |
| `antigravity`                  | `~/.gemini/config/AGENTS.md` for standalone or dedicated rules     |
| `opencode`                     | `$XDG_CONFIG_HOME/opencode/AGENTS.md` (defaults under `~/.config`) |

The CLI respects `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `OPENCODE_CONFIG_DIR`.
Reconcile any active Codex `AGENTS.override.md` before syncing Codex.
The generated Codex file, including handwritten content, must fit the
configured `project_doc_max_bytes` budget (32 KiB by default). Sync checks
the unprofiled limit and any stricter limits in the profiles it finds.
Gemini keeps the default `GEMINI.md` in its discovery list even when a
workspace changes the preferred filename. Sync uses that stable global file
and checks filenames from system settings, user settings and the current
workspace hierarchy for collisions and duplicate headings. Run the check
from each workspace that has its own settings. Other workspaces and future
overrides are outside this check. Sync rejects a nonempty `GEMINI_CLI_HOME`
and environment expressions in Gemini context filenames. Additional Gemini
include directories must be empty. Nonstandard system configuration paths
can be specified with `CLAUDIUS_CODEX_SYSTEM_CONFIG_PATH` and
`CLAUDIUS_OPENCODE_SYSTEM_DIR`. Keep them aligned with the agents' actual
system configuration. Reconcile any
old managed block in `~/.gemini/AGENTS.md` before switching. Antigravity also
reads the Gemini file.
With `all`, common rules go there once. An Antigravity sync reuses that file
if already managed. Reconcile an existing standalone block before switching
to shared discovery.

**Private rules.** Keep `rules.private/` beside `rules/`, outside version control
and build inputs. Use mode 0700 for private directories and 0600 for their files.
Sync rejects group or other access on private input directories and files.
It also rejects paths where resolving symlinks before or after `..` changes
the destination.
Put Markdown files in `shared/` only for instructions intended for every agent,
or use `claude-code/`, `codex/`, `antigravity/` or `opencode/` for one target.
Shared rules follow public rules, then agent rules, each group sorted by filename.
Run sync from a trusted workspace outside the destination directories and
their ancestors. Sync rejects destinations within the working tree before
creating any files. Even for public rules, it scans the tree, including hidden
directories, for standard instruction files, nested Claude rules, configured
Gemini filenames and Codex fallback filenames.
The scan reads descendant Gemini, Codex and OpenCode settings before checking
these files. Sync also checks named Codex profiles (`<name>.config.toml`)
in both the default and configured Codex home, including their instruction
paths and document size limits.
It checks links and indirect imports before writing. Directory symlinks,
unreadable directories, or more than one million directory entries and filename
probes combined stop the scan. Run from a smaller trusted workspace if needed.
The same name restrictions apply. The CLI rejects `gemini/` private rules because
the file is shared. Before adding Claude-only rules to the default Claude file,
run `claudius context sync --global --agent opencode` and keep its native
instruction file in place for both the active profile and the default XDG
location. Without it, OpenCode can read Claude instructions
as a fallback. OpenCode also looks for instructions in the working directory.
For Claude-only rules, keep a regular `AGENTS.md` beside `CLAUDE.md` containing
only the public rules in manifest order or the single line
`Use shared instructions only.`. Sync never creates this file.
Sync checks local OpenCode instruction paths from global and
workspace settings. Wildcards and dynamic instruction expressions cannot
be bounded reliably and stop cross-agent sync. Keep private sources available: if a previously managed
private rule disappears, sync stops. Review its marked entry locally before
intentional removal. Private output requires mode 0600.

**First sync and recovery.** Without markers, sync appends a block and stops
on matching Markdown headings. Reconcile duplicates manually. Subsequent runs
replace only the block between the standalone lines
`<!-- claudius:managed:start -->` and `<!-- claudius:managed:end -->`.
Everything outside remains byte-for-byte intact. Malformed markers, linked
targets and conflicting paths stop the operation. New files use mode 0600.
Existing Unix permission bits are preserved. Sync refuses replacements that
would change ownership or drop extended attributes or access control lists.
On SELinux systems the staged file must have the same label as the original.
Keep private directories free of symlinks. Discovery checks also reject
paths that differ only in Unicode normalization or case. Sync checks local
`@` imports in existing and proposed instructions recursively. It treats
possible references conservatively, including examples in Markdown. Dynamic
references, imports of sync targets and unverifiable external imports stop
sync. The traversal is limited to 512 files and 4 MiB per existing or proposed file.

Use `--backup` to keep a protected `.claudius-context-*.bak` beside each
changed existing file. Sync prepares all replacements first, then renames
each atomically. Replacing existing files requires filesystem support for
atomic exchange. Sync retains the displaced file beside the target as
`.claudius-context-*.recovery` even without `--backup`. An editor may still
write to that file through an open handle. Rollback and interrupted staging
can also leave recovery files. Treat these files as private. After closing
editors and reconciling any edits, remove unneeded recovery files manually.
On a write failure it attempts to restore earlier files.
This cannot recover automatically from a process crash. Stop concurrent
writers and inspect the backups before restoring any file manually.

### `claudius context append`

Append instructions or rules to the agent's context file (CLAUDE.md for Claude/Claude Code, GEMINI.md for Gemini, AGENTS.md for Codex, OpenCode, and Antigravity).

```bash
# Append the rule created by config init
claudius context append example

# For the following examples, create the named rules in rules/ first.
# Append to specific project
claudius context append testing --path /path/to/project

# Use custom template file
claudius context append --template-path ./my-template.md

# Append directly in $HOME. For native agent paths use context sync instead.
claudius context append example --global

# Use specific agent
claudius context append security --agent codex
claudius context append testing --agent gemini
```

### `claudius context install`

Install context rules to project-local .agents/rules directory.

This command copies rules from your global rules directory to a project-local
directory and adds a managed rule reference section to the current agent's
context file (CLAUDE.md, GEMINI.md, or AGENTS.md). The section lists each
installed rule explicitly with its file path.

**Key features:**

- Keeps context files compact while including many rules
- Managed rule reference section is idempotent (updates existing section without
  duplication)
- Lists specific file paths for each rule
- Supports subdirectories and preserves directory structure

```bash
# Install specific rules after creating the corresponding files in rules/
claudius context install security testing performance

# Install ALL rules from rules directory (including subdirectories)
claudius context install --all

# Install to specific project
claudius context install security --path /path/to/project

# Use custom install directory
claudius context install security --install-dir ./.claude/rules

# Use specific agent
claudius context install security --agent gemini
```

The managed rule reference section looks like:

```markdown
<!-- CLAUDIUS_RULES_START -->
# External Rule References

The following rules from `.agents/rules` are installed:

- `.agents/rules/security.md`: security
- `.agents/rules/testing.md`: testing

Read these files to understand the project conventions and guidelines.
<!-- CLAUDIUS_RULES_END -->
```

### `claudius context list`

List available rules and templates in the rules directory.

```bash
# Simple list
claudius context list

# Show nested directories as a tree
claudius context list --tree
```

### `claudius secrets run`

Execute commands with automatic secret resolution from environment variables.
Use synthetic inputs for diagnostics and profiling. Debug and trace logs can
contain secret values, including resolved credentials. Keep sensitive output
out of issue reports, commits and shared logs.

```bash
# For op:// references, configure [secret-manager] with type = "1password" first.
# Run with resolved secrets
CLAUDIUS_SECRET_API_KEY=op://vault/api/key claudius secrets run -- npm start

# Run interactive commands
CLAUDIUS_SECRET_PGPASSWORD=op://vault/db/password claudius secrets run -- psql -U admin

# Multiple secrets
export CLAUDIUS_SECRET_AWS_ACCESS_KEY_ID=op://vault/aws/access-key
export CLAUDIUS_SECRET_AWS_SECRET_ACCESS_KEY=op://vault/aws/secret-key
claudius secrets run -- aws s3 ls

# Expand nested references in the child shell
export CLAUDIUS_SECRET_ACCOUNT_ID="12345"
export CLAUDIUS_SECRET_API_URL='https://api.example.com/$CLAUDIUS_SECRET_ACCOUNT_ID/v1'
claudius secrets run -- sh -c 'curl "$API_URL/users"'
# Resolves to: https://api.example.com/12345/v1/users
```

Features:

- Automatic secret resolution with [1Password configured](#secret-management)
- DAG-based variable expansion for nested references
- Full stdio inheritance for interactive commands
- Signal forwarding (Ctrl+C works correctly)
- Environment variable injection without prefix
- Circular dependency detection

## Configuration Files

### Directory Structure

```text
~/.config/claudius/
├── config.toml        # Claudius app configuration (optional)
├── global_context.toml # Ordered public rule names for context sync (optional)
├── rules.private/      # Optional private inputs, excluded from Git and builds
├── mcpServers.json    # MCP server definitions
├── claude.settings.json # Claude/Claude Code settings (optional)
├── codex.settings.toml  # Codex settings (optional)
├── codex.requirements.toml # Codex requirements (admin-enforced, optional)
├── codex.managed_config.toml # Codex managed defaults (admin-managed, optional)
├── gemini.settings.json # Gemini settings (optional)
├── gemini.system_defaults.json # Gemini system defaults (optional)
├── opencode.settings.json # OpenCode v2 settings (optional)
├── antigravity.settings.json # Antigravity CLI settings (optional)
├── settings.json      # Legacy alias for claude.settings.json (backward compatible)
├── skills/            # Skills (shared + agent-specific)
│   ├── <skill>/       # Shared skill
│   │   ├── skill.yaml # Canonical metadata (preferred)
│   │   ├── instructions.md # Canonical instructions (preferred)
│   │   ├── scripts/   # Optional shared resources
│   │   ├── references/
│   │   ├── assets/
│   │   ├── targets/   # Optional target-specific body overrides / fragments
│   │   │   ├── <agent>.md
│   │   │   ├── <agent>.prepend.md
│   │   │   └── <agent>.append.md
│   │   └── SKILL.md   # Legacy passthrough format (supported)
│   └── <agent>/       # Optional agent override (claude, claude-code, gemini, codex, opencode, antigravity)
│       └── <skill>/   # Agent-specific skill
│           └── SKILL.md # Deprecated full override compatibility path
├── commands/
│   └── gemini/       # Gemini custom commands
│       └── *.toml
├── agents/
│   ├── gemini/       # Gemini custom agents
│   │   └── *.md
│   ├── claude-code/  # Claude Code subagents
│   │   └── *.md
│   └── antigravity/  # Antigravity custom agents
│       └── *.md
└── rules/             # Context file templates
    └── *.md           # Rule files
```

### mcpServers.json

Define your MCP servers:

```json
{
  "mcpServers": {
    "server-name": {
      "command": "executable-command",
      "args": ["arg1", "arg2"],
      "env": {
        "API_KEY": "your-key"
      }
    }
  }
}
```

### claude.settings.json (Optional)

Configure Claude/Claude Code settings:

```json
{
  "$schema": "https://json.schemastore.org/claude-code-settings.json",
  "apiKeyHelper": "/path/to/key-generator.sh",
  "attribution": {
    "commit": "",
    "pr": "",
    "sessionUrl": false
  },
  "cleanupPeriodDays": 20,
  "env": {"CUSTOM_VAR": "value"},
  "permissions": {
    "allow": ["Bash(npm run lint)"],
    "ask": ["Bash(git push:*)"],
    "deny": ["Write(/etc/*)"],
    "defaultMode": "acceptEdits"
  },
  "preferredNotifChannel": "terminal_bell"
}
```

### codex.settings.toml (Optional)

Configure Codex CLI settings (merged into `.codex/config.toml` or `~/.codex/config.toml`):

```toml
# model = "gpt-5.5"
# approval_policy = "on-request"
```

### codex.requirements.toml (Optional)

Admin-enforced constraints for Codex (synced with `--codex-requirements`):

- Target (Unix): `/etc/codex/requirements.toml`
- Target (Windows): `%ProgramData%\\OpenAI\\Codex\\requirements.toml`
- Override target path: `CLAUDIUS_CODEX_REQUIREMENTS_PATH`

```toml
# allowed_approval_policies = ["untrusted", "on-request", "never"]
# allowed_sandbox_modes = ["read-only", "workspace-write"]
```

### codex.managed_config.toml (Optional)

Admin-managed defaults for Codex (synced with `--codex-managed-config`):

- Target (Unix): `/etc/codex/managed_config.toml`
- Target (Windows/non-Unix): `~/.codex/managed_config.toml`
- Override target path: `CLAUDIUS_CODEX_MANAGED_CONFIG_PATH`

```toml
# approval_policy = "on-request"
# sandbox_mode = "workspace-write"
```

### gemini.settings.json (Optional)

Configure Gemini CLI settings (category-based schema):

```json
{
  "$schema": "https://raw.githubusercontent.com/google-gemini/gemini-cli/main/schemas/settings.schema.json",
  "general": {},
  "ui": {},
  "tools": {},
  "context": {},
  "privacy": {},
  "telemetry": {}
}
```

### gemini.system_defaults.json (Optional)

Configure Gemini CLI system defaults (synced with `--gemini-system-defaults`):

- Target (Unix): `/etc/gemini-cli/system-defaults.json`
- Override target path: `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`

```json
{
  "$schema": "https://raw.githubusercontent.com/google-gemini/gemini-cli/main/schemas/settings.schema.json",
  "billing": {
    "project": "shared-project"
  },
  "policyPaths": ["/etc/gemini-cli/policy.json"],
  "adminPolicyPaths": ["/etc/gemini-cli/admin-policy.json"]
}
```

### config.toml (Optional)

Configure Claudius application settings:

```toml
# Default agent configuration (optional)
[default]
agent = "claude-code"  # also codex, antigravity, opencode, gemini (deprecated), claude (legacy)
context-file = "CLAUDE.md"  # config init recognizes CLAUDE.md, AGENTS.md and GEMINI.md

# Secret Manager Configuration (optional)
[secret-manager]
type = "1password"  # Vault resolution is not implemented

[secret-manager.onepassword]
# Optional auth policy for 1Password resolution during `claudius secrets run`.
# Leave `mode` unset to keep using your ambient `op` environment.
mode = "service-account"  # or "desktop" or "manual"
service-account-token-path = "~/.config/op/service-accounts/headless-linux-cli.token"

# When using 1Password:
# - Install 1Password CLI (`op`)
# - Choose one of:
#   - `mode = "desktop"` for desktop app integration
#   - `mode = "manual"` after `op signin`
#   - `mode = "service-account"` for headless hosts
# - Use op:// references in CLAUDIUS_SECRET_* variables
#
# For op:// references in URLs, use {{op://...}} syntax:
# CLAUDIUS_SECRET_URL=https://api.example.com/{{op://vault/item/field}}/endpoint
```

### Skills

Create skills in `~/.config/claudius/skills/`:

```bash
# Create a canonical skill
mkdir -p ~/.config/claudius/skills/my-skill
cat <<'EOF' > ~/.config/claudius/skills/my-skill/skill.yaml
version: 1
name: my-skill
description: Describe when to use this skill.
targets:
  claude-code:
    invocation: manual
EOF
cat <<'EOF' > ~/.config/claudius/skills/my-skill/instructions.md
# My Skill

Skill instructions go here.
EOF

# Publish the skill to Claude Code in this project
claudius skills sync --agent claude-code
```

Preferred canonical skills use `skill.yaml` for portable metadata and
`instructions.md` for the shared Markdown body. Optional `scripts/`,
`references/`, and `assets/` directories are copied as-is. If you need
agent-specific body differences, add `targets/<agent>.md` for a full override or
`targets/<agent>.prepend.md` / `targets/<agent>.append.md` for smaller fragments.

Codex `agents/openai.yaml` output is optional. Add a `codex` target only when
you need documented Codex-specific metadata such as `interface`,
`dependencies`, or an explicit hidden helper skill:

```yaml
targets:
  codex:
    allow-implicit-invocation: false
```

If `allow-implicit-invocation` is omitted, Claudius leaves Codex implicit skill
discovery at its default behavior.

Legacy passthrough skills with top-level `SKILL.md` remain supported. Full
agent override directories under `skills/<agent>/<skill>/SKILL.md` also remain
supported for compatibility, but they are deprecated in favor of canonical
target overlays.

Global skill directories include `~/.claude/skills/` (Claude and Claude Code),
`~/.gemini/skills/` (Gemini), `~/.gemini/config/skills/` (Antigravity) and
`~/.config/opencode/skills/` (OpenCode by default). Codex skills default to the official
`~/.agents/skills/` search path. Configure optional Codex compatibility output in
`~/.config/claudius/config.toml`:

```toml
[codex]
skill-target = "auto" # auto | agents | both | codex
```

`auto` and `agents` publish to `~/.agents/skills/`. Use `both` only when you still
need compatibility copies in `~/.codex/skills/`.

By default, skill and auxiliary file sync is non-destructive. Use `--prune` to remove
stale files that Claudius previously deployed. Pruning only touches files tracked in
Claudius-managed target trees and leaves unrelated files alone.

To override a shared skill for a specific agent, you can still place it under
`~/.config/claudius/skills/<agent>/<skill>/SKILL.md` (agents: claude,
claude-code, gemini, codex, opencode, antigravity), but this full-directory override path is
deprecated. Prefer target-specific overlays in `skill.yaml` and optional
`targets/<agent>.md` or fragment files. Use `claudius skills migrate` to convert
supported deprecated overrides automatically.

When present, `claudius config sync` also deploys:

- `~/.config/claudius/commands/gemini/*.toml` → `.gemini/commands/` or `~/.gemini/commands/`
- `~/.config/claudius/agents/gemini/*.md` → `.gemini/agents/` or `~/.gemini/agents/`
- `~/.config/claudius/agents/claude-code/*.md` → `.claude/agents/` or `~/.claude/agents/`
- `~/.config/claudius/agents/antigravity/*.md` → `.agents/agents/` or `~/.gemini/config/agents/`

Skill deployment during `claudius config sync` depends on the target:

- Claude, Claude Code, Gemini, OpenCode and Antigravity sync skills when the selected scope supports
  agent-native skill directories
- Codex skills remain explicit via `claudius skills sync --agent codex`
- Claude Code managed and local scopes skip automatic skill sync

Gemini extensions are not managed by Claudius. Install and update them through the Gemini CLI
extension workflow, then keep extension-specific settings in `gemini.settings.json` if needed.

### Migration: commands → skills

If you previously stored slash commands in `commands/*.md`, move them into skills:

Claude Code still supports `.claude/commands/*.md`, but Claudius does not sync that
surface yet. Skills keep a single cross-agent source of truth inside Claudius.

```bash
# Example: quick compatibility migration from a legacy command to a passthrough skill
mkdir -p ~/.config/claudius/skills/my-command
mv ~/.config/claudius/commands/my-command.md ~/.config/claudius/skills/my-command/SKILL.md

# Then sync. For long-term maintenance, split the skill into skill.yaml +
# instructions.md afterward.
claudius skills sync
```

### Context File Rules

Create reusable templates in `~/.config/claudius/rules/`:

```bash
# Create a rule
printf '%s\n' '# Security Rules' '' 'Always validate input...' > ~/.config/claudius/rules/security.md

# Apply the rule to CLAUDE.md (default)
claudius context append security

# Apply to agent-specific context files
claudius context append security --agent codex   # → AGENTS.md
claudius context append security --agent gemini  # → GEMINI.md
```

### Context Management Strategies

Claudius offers two ways to manage project context:

1. **context append**: Directly appends rules to CLAUDE.md, GEMINI.md, or AGENTS.md
   - Best for: Small number of rules, simple projects
   - Result: All content in one file

2. **context install**: Copies rules to `.agents/rules/` with a managed rule reference section
   - Best for: Many rules, complex projects, team collaboration
   - Result: Compact context file + organized rule structure

## Environment Variables

- `CLAUDIUS_CONFIG` - Default path for MCP servers configuration source (`mcpServers.json`)
- `TARGET_CONFIG_PATH` - Override target config path for `claudius config sync`
- `CLAUDIUS_CLAUDE_CODE_MANAGED_DIR` - Override Claude Code managed config directory
- `CLAUDIUS_CODEX_REQUIREMENTS_PATH` - Override Codex `requirements.toml` target path
- `CLAUDIUS_CODEX_MANAGED_CONFIG_PATH` - Override Codex `managed_config.toml` target path
- `GEMINI_CLI_SYSTEM_SETTINGS_PATH` - Override Gemini CLI system settings path (used with `--gemini-system`)
- `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` - Override Gemini CLI system defaults path (used with `--gemini-system-defaults`)
- `XDG_CONFIG_HOME` - Base directory for configuration files
- `CLAUDIUS_SECRET_*` - Environment variables for secret injection (prefix is removed)
- `CLAUDIUS_TEST_MOCK_OP` - Enable mock mode for 1Password CLI (for testing)

### Variable Expansion

Claudius supports DAG-based variable expansion for nested environment variable references:

```bash
# Define variables with references
export CLAUDIUS_SECRET_HOST="api.example.com"
export CLAUDIUS_SECRET_PORT="8443"
export CLAUDIUS_SECRET_PROTOCOL="https"
export CLAUDIUS_SECRET_SERVER_URL='$CLAUDIUS_SECRET_PROTOCOL://$CLAUDIUS_SECRET_HOST:$CLAUDIUS_SECRET_PORT'
export CLAUDIUS_SECRET_API_ENDPOINT='$CLAUDIUS_SECRET_SERVER_URL/v2/production'

# Expand the injected value in the child shell, after Claudius sets it
claudius secrets run -- sh -c 'echo "$API_ENDPOINT"'
# Output: https://api.example.com:8443/v2/production
```

Features:

- Supports both `$VAR` and `${VAR}` syntax
- Automatic topological sorting for correct resolution order
- Circular dependency detection
- Works with 1Password references (resolved first, then expanded)

## Merge Strategies

### MCP Servers

- New servers are added
- Existing servers with same name are replaced
- Other servers remain unchanged

### Settings

- Only specified fields are updated
- Unspecified fields remain unchanged
- All other configuration content is preserved

### Skills

- All skill directories are synced
- Existing skills are overwritten
- Removed source files stay deployed unless `--prune` is used
- `--prune` removes only files previously deployed by Claudius

## Code Coverage

Claudius maintains high code quality standards with comprehensive test coverage:

### Coverage goals

The project aims for 90% line coverage, 85% branch coverage and 100% function
coverage. CI generates LCOV and attempts to upload it to Codecov. It does not
enforce these percentages. The optional local `just coverage-detailed` script
uses a separate threshold (80% by default, configurable with `--min-coverage`).

### Running Coverage

```bash
# Check test statistics
just test-stats

# Run coverage analysis (requires cargo-llvm-cov)
just coverage

# Generate HTML report
just coverage-html

# Run with detailed options
just coverage-detailed --min-coverage 90
```

For coverage setup instructions, see CLAUDE.md.

## Advanced Usage

### Multi-Project Setup

```bash
# Global Claude Code configuration
claudius config sync --global --agent claude-code

# Project-specific configuration
cd /path/to/project
claudius config sync --agent claude-code  # Creates .mcp.json and .claude/settings.json

# Project instructions from the bootstrap rule
claudius context append example
```

### Multi-Agent Support

```bash
# Configure for different AI agents
claudius config sync --agent codex   # Creates .codex/config.toml
claudius config sync --agent opencode  # Creates opencode.json
claudius config sync --agent antigravity  # Creates .agents/mcp_config.json
```

To change the default, set `agent = "codex"` in the `[default]` table of
`config.toml`. Edit the existing table if present.

### Secret Management

Set `type = "1password"` under `[secret-manager]` in [config.toml](#configtoml-optional).
Use `[secret-manager.onepassword]` to select an authentication mode when needed.
The `vault` placeholder leaves references unresolved.

```bash
# Use secrets in environment
export CLAUDIUS_SECRET_API_KEY=op://vault/api/key
export CLAUDIUS_SECRET_DB_PASS=op://vault/db/password

# For op:// references in URLs, use {{op://...}} delimiter syntax
export CLAUDIUS_SECRET_BASE_URL="https://api.example.com/v1/{{op://vault/account/id}}/{{op://vault/region/code}}"
export CLAUDIUS_SECRET_AUTH="Bearer {{op://vault/tokens/api}}"

# Run command with resolved secrets
claudius secrets run -- ./my-app
# API_KEY, DB_PASS, BASE_URL, and AUTH are available to my-app with resolved values
```

Environment overrides are also available when you need to switch auth policy without editing
`config.toml`:

```bash
export CLAUDIUS_1PASSWORD_MODE=service-account
export CLAUDIUS_1PASSWORD_SERVICE_ACCOUNT_TOKEN_PATH=~/.config/op/service-accounts/headless-linux-cli.token
```

For backward compatibility, Claudius also accepts the legacy names
`CLAUDIUS_OP_MODE` and `CLAUDIUS_OP_SERVICE_ACCOUNT_TOKEN_PATH`.

### Team Collaboration

Keep `rules.private/`, credentials, backups and generated agent files out of
Git and build inputs. Share only reviewed public sources. For example, copy
the bootstrap rule into a separate, new repository:

```bash
(
  set -eu
  mkdir team-configs
  cd team-configs
  git init
  mkdir rules
  cp "${XDG_CONFIG_HOME:-$HOME/.config}/claudius/rules/example.md" rules/example.md
  printf '%s\n' '/rules.private/' > .gitignore
  git add -- .gitignore rules/example.md
  git diff --cached
)
```

Check the staged paths and content for sensitive information before running
`git -C team-configs commit -S -m "chore: share public team rules"`. Ignore rules do not
protect files already tracked by Git. Team members can copy the reviewed
rule into their Claudius `rules/` directory and run
`claudius context install example` from their project.

## Troubleshooting

### Configuration not found

```bash
# Check configuration directory
ls -la ~/.config/claudius/

# Use custom path
claudius config sync --config /custom/path/mcpServers.json
```

### Permission errors

```bash
# Check file permissions
ls -la ~/.claude.json                    # Claude Code MCP servers
ls -la ~/.claude/settings.json           # Claude Code settings
ls -la "$XDG_CONFIG_HOME/Claude/claude_desktop_config.json"  # Claude Desktop (legacy / best-effort)
ls -la ./.mcp.json

# Preview as the intended user after checking ownership and permissions
claudius config sync --global --agent claude-code --dry-run
```

### JSON validation

```bash
# Validate JSON syntax
jq . ~/.config/claudius/mcpServers.json
```

### Nix build issues

If you're using claudius in a Nix flake and encounter test failures:

```bash
# The flake automatically sets CLAUDIUS_TEST_MOCK_OP=1
# This enables mock mode for 1Password CLI in sandboxed builds
```

### Test execution

For a reproducible test run, `just test` and `just check` set
`CLAUDIUS_TEST_MOCK_OP=1`, as do CI and the Nix package tests. Unit tests
mock 1Password reads. Integration tests can launch a normally compiled
binary, so set the variable explicitly when invoking Cargo directly.

```bash
CLAUDIUS_TEST_MOCK_OP=1 cargo test --locked --workspace --all-features
just test
just check
```

## Development

For development documentation including:

- Build instructions and testing
- Code style and linting guidelines
- Dependency management
- Contributing guidelines
- Architecture details

Please see [CLAUDE.md](./CLAUDE.md).

## Release Tracking

For release history and user-facing change summaries, use:

- [GitHub Releases](https://github.com/cariandrum22/claudius/releases)
- [CHANGELOG.md](./CHANGELOG.md)

Avoid treating this README as a second version ledger. The changelog is the
source of truth for version-by-version release notes.

## Project Background

This is a personal utility I developed for multi-agent configuration management, but it also serves as an experimental project for AI-agent-driven development workflows. The codebase contains substantial contributions from generative AI, with the initial codebase largely written by Claude Code.

### AI-Generated Code Notice

This project represents an experiment in AI-assisted software development. A significant portion of the code, particularly the initial implementation, was generated by Claude Code and other AI assistants. This collaborative approach between human and AI demonstrates new possibilities in software development workflows.

#### AI Tools and Providers

This repository has been developed with assistance from AI coding tools (not runtime dependencies), primarily:

- OpenAI ChatGPT (GPT-5 series) — design discussions, implementation suggestions, and documentation drafts
- OpenAI Codex CLI — coding-agent workflows for refactors, feature work, and test setup
- Anthropic Claude Code — substantial implementation contributions and iterative improvements

All AI-assisted changes are reviewed by maintainers and validated via formatting, linting, and tests. AI output can be incorrect; please file issues if you spot problems. We avoid including secrets or sensitive data in prompts.

### Copyright Statement

Unless explicitly stated otherwise, I do not claim copyright on the code in this repository. The extensive use of AI-generated content makes traditional copyright attribution complex and, in the spirit of open collaboration, unnecessary for this project.

## License

MIT License

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for local checks, signing and PR conventions.

Contributions are welcome! Please read our development documentation in [CLAUDE.md](./CLAUDE.md) before submitting pull requests.

## Links

- [Model Context Protocol (MCP)](https://modelcontextprotocol.io/)
- [Project Documentation](./CLAUDE.md)
- [Anthropic Claude](https://www.anthropic.com/claude)
- [OpenAI Codex](https://openai.com/blog/openai-codex)
- [Google Gemini](https://gemini.google.com/)
