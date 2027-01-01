# Claudius - AI agent configuration management

## Overview

Claudius manages MCP servers, settings, skills and instructions for Claude Code,
Codex, OpenCode v2 and Antigravity CLI. Gemini CLI is deprecated. Claude Desktop
retains legacy MCP support. See the [support matrix](README.md#support-matrix)
for the files each agent uses.

## Quick Start

Before running any subcommands, you can list the reorganized CLI surface:

```bash
claudius --list-commands
```

### Prerequisites

- Rust 1.101.0 or higher
- Nix 2.19.0 or higher (optional, for development)

### Basic Usage

```bash
# Initialize sources and project instructions. Decline overwrites to keep existing files.
claudius config init

# Preview project and global settings for Claude Code
claudius config sync --agent claude-code --dry-run
claudius config sync --global --agent claude-code --dry-run

# Append the example rule created by config init
claudius context append example
```

## Features

### 1. Configuration Management

- **MCP Server Configurations**: Define and manage Model Context Protocol servers
- **Claude Settings**: Manage API keys, environment variables, permissions, and other Claude settings
- **Skills**: Render and publish shared skills with agent-specific overlays
- **Instructions**: Manage local and global CLAUDE.md, AGENTS.md and GEMINI.md files
- **Secret Management**: Resolve 1Password references with `claudius secrets run`. Vault is unimplemented.

### 2. Multi-Project Support

- **Project-Local Configurations**: Each project can have its own `.mcp.json` and `.claude/settings.json`
- **Global Configurations**: Maintain system-wide settings in the agent’s global config files (e.g. Claude Desktop: `claude_desktop_config.json`, Claude Code: `~/.claude.json` + `~/.claude/settings.json`)
- **Configuration Separation**: MCP servers and settings are managed in separate files for project-local mode

### 3. Team Collaboration

- **Version Control**: Share reviewed public sources only. Keep credentials and `rules.private/` out of Git and build inputs.
- **Configuration Sharing**: Share MCP servers, skills, and rules across teams
- **Consistent Environments**: Ensure all team members use the same Claude configuration

### 4. Secure Command Execution

- **Run Command**: Execute any command with automatic secret resolution
- **Interactive Support**: Full stdio inheritance for interactive applications
- **Signal Handling**: Proper signal forwarding (e.g., Ctrl+C)
- **Environment Injection**: Seamless environment variable injection from secret managers

## File Structure & Architecture

### Configuration Sources

```text
$XDG_CONFIG_HOME/claudius/     # or ~/.config/claudius/
├── config.toml                # Claudius app configuration (optional)
├── global_context.toml        # Ordered list of public rules for context sync (optional)
├── rules.private/             # Local private rules for context sync (optional)
├── mcpServers.json            # MCP server definitions
├── claude.settings.json       # Claude / Claude Code settings (optional)
├── codex.settings.toml        # Codex settings (optional)
├── codex.requirements.toml    # Codex admin-enforced requirements (optional)
├── codex.managed_config.toml  # Codex managed defaults (optional)
├── gemini.settings.json       # Gemini settings (optional)
├── gemini.system_defaults.json # Gemini system defaults (optional)
├── opencode.settings.json     # OpenCode v2 settings (optional)
├── antigravity.settings.json  # Antigravity CLI settings (optional, global only)
├── settings.json              # General Claude settings (optional)
├── commands/
│   └── gemini/                # Gemini custom commands (*.toml)
├── agents/
│   ├── gemini/                # Gemini custom agents (*.md)
│   ├── claude-code/           # Claude Code subagents (*.md)
│   └── antigravity/           # Antigravity custom agents (*.md)
├── skills/                    # Skills (shared + agent-specific)
│   ├── <skill>/               # Shared skill
│   │   ├── skill.yaml         # Canonical metadata (preferred)
│   │   ├── instructions.md    # Canonical instructions (preferred)
│   │   ├── scripts/           # Optional shared resources
│   │   ├── references/
│   │   ├── assets/
│   │   ├── targets/           # Optional target-specific body overrides / fragments
│   │   │   ├── <agent>.md
│   │   │   ├── <agent>.prepend.md
│   │   │   └── <agent>.append.md
│   │   └── SKILL.md           # Legacy passthrough format (supported)
│   └── <agent>/               # Optional agent override (claude, claude-code, gemini, codex, opencode, antigravity)
│       └── <skill>/           # Agent-specific skill
│           └── SKILL.md       # Deprecated full override compatibility path
└── rules/                     # CLAUDE.md templates
    └── *.md                   # Rule files (markdown)
```

### Target Locations

The project tree combines the default paths for several agents and commands.
Each command writes only its own targets. Codex and Antigravity share
`.agents/skills/` by default. Use `--prune` with only one of them there.
`context install` uses the separate `.agents/rules/` directory unless
`--install-dir` overrides it.

```text
Project directory:
├── .mcp.json                  # Project-local MCP servers configuration
├── .claude/
│   ├── settings.json          # Project-local Claude Code settings (when using --agent claude-code)
│   ├── agents/                # Project-local Claude Code subagents
│   └── skills/                # Project-local skills (Claude)
├── .codex/
│   ├── config.toml            # Codex settings and MCP servers
│   └── skills/                # Project-local Codex compatibility skills (optional)
├── .gemini/
│   ├── settings.json          # Project-local Gemini settings + MCP servers (when using --agent gemini)
│   ├── commands/              # Project-local Gemini commands
│   ├── agents/                # Project-local Gemini agents
│   └── skills/                # Project-local skills (Gemini)
├── .opencode/
│   └── skills/                # Project-local skills (OpenCode)
├── opencode.json              # Project-local OpenCode v2 settings + MCP servers (mcp.servers)
├── .agents/
│   ├── mcp_config.json        # Antigravity MCP servers
│   ├── agents/                # Antigravity custom agents
│   ├── skills/                # Antigravity and Codex skills
│   └── rules/                 # Rules copied by context install
├── CLAUDE.md                  # Claude and Claude Code instructions
├── AGENTS.md                  # Codex, Antigravity and OpenCode instructions
└── GEMINI.md                  # Gemini instructions

Global targets (--global):
├── Claude Desktop: $XDG_CONFIG_HOME/Claude/claude_desktop_config.json
├── Claude Code: ~/.claude.json + ~/.claude/settings.json
├── Codex: ~/.codex/config.toml
├── Gemini: ~/.gemini/settings.json + /etc/gemini-cli/settings.json + /etc/gemini-cli/system-defaults.json
├── OpenCode: $OPENCODE_CONFIG_DIR or $XDG_CONFIG_HOME/opencode (default ~/.config/opencode)/opencode.json
├── Antigravity: ~/.gemini/config/mcp_config.json + ~/.gemini/antigravity-cli/settings.json (agents: ~/.gemini/config/agents)
└── Skills: ~/.claude/skills (Claude), ~/.gemini/skills (Gemini), ~/.agents/skills (Codex, default), ~/.codex/skills (Codex compatibility), ~/.config/opencode/skills (OpenCode), ~/.gemini/config/skills (Antigravity)
```

### Data Flow

**Project-Local Mode (default):**

```text
┌─────────────────┐     ┌──────────────────┐     ┌──────────────────────┐
│ Config Sources  │────▶│    Claudius      │────▶│ ./.mcp.json          │
│ • mcpServers    │     │ • Read configs   │     │ ./.claude/settings.json│
│ • settings      │     │ • Split output   │     │                      │
└─────────────────┘     └──────────────────┘     └──────────────────────┘
```

**Global Mode (--global):**

- Claude Desktop: MCP servers → `$XDG_CONFIG_HOME/Claude/claude_desktop_config.json`
- Claude Code: MCP servers → `~/.claude.json`, settings → `~/.claude/settings.json`
- Codex: settings + MCP servers → `~/.codex/config.toml`
- Gemini: settings + MCP servers → `~/.gemini/settings.json`
- OpenCode: settings + MCP servers (v2 `mcp.servers`) → `~/.config/opencode/opencode.json`
- Antigravity: MCP servers → `~/.gemini/config/mcp_config.json`, settings → `~/.gemini/antigravity-cli/settings.json`
- Gemini system settings: `claudius config sync --global --agent gemini --gemini-system` → `/etc/gemini-cli/settings.json`
- Gemini system defaults: `claudius config sync --global --agent gemini --gemini-system-defaults` → `/etc/gemini-cli/system-defaults.json`

## Command Reference

### Migrating from legacy `claudius sync`

Earlier releases exposed a single `claudius sync` command. The refactored CLI
splits responsibilities across dedicated verbs:

- `claudius config sync` replaces project-local sync
- `claudius config sync --global` replaces global sync
- `claudius skills sync` replaces the manual skills deployment step

Run `claudius --list-commands` to see the complete tree of available verbs at
any time.

### `claudius config init`

Run `claudius config init` from the intended project. This creates missing
configuration sources and initializes project instructions (by default
`CLAUDE.md` and an `AGENTS.md` symlink). Answer **No** to keep existing
project instructions.

**Back up your files first.** `--force` replaces both instruction files without a prompt or
backup and resets source templates. It recursively deletes and recreates
`skills/`, `rules/`, `commands/gemini/` and the Gemini, Claude Code and
Antigravity subdirectories of `agents/`.
See the [initialization details](README.md#claudius-config-init).

Creates default:

- `mcpServers.json` with filesystem MCP server example
- `settings.json` with default Claude settings
- `claude.settings.json` with preferred Claude / Claude Code settings
- `codex.settings.toml` with default Codex settings
- `codex.requirements.toml` with Codex requirements template
- `codex.managed_config.toml` with Codex managed defaults template
- `gemini.settings.json` with Gemini settings template
- `gemini.system_defaults.json` with Gemini system defaults template
- `opencode.settings.json` with an empty OpenCode v2 settings object
- `antigravity.settings.json` with an empty Antigravity CLI settings object
- `config.toml` with commented configuration options
- `commands/gemini/` for Gemini custom commands
- `agents/gemini/` for Gemini custom agents
- `agents/claude-code/` for Claude Code subagents
- `agents/antigravity/` for Antigravity custom agents
- `skills/example/skill.yaml` - Example canonical skill metadata
- `skills/example/instructions.md` - Example canonical skill instructions
- `rules/example.md` - Example CLAUDE.md rule

### `claudius config sync`

- `--agent` selects one agent and overrides the configured default.
- Without `--agent`, a configured `[default].agent` selects only that agent
  in both project and global modes.
- Only when both `--agent` and `[default].agent` are unset does plain
  `config sync --global` detect agents from source settings. Custom paths,
  scopes and agent-specific system options disable detection. The project-local
  fallback is legacy `claude`.

Select `--agent claude-code` for Claude Code settings. See
[target selection](README.md#claudius-config-sync).

Deprecated full override skill directories under `skills/<agent>/<skill>/` still sync for
Claude Code and Gemini compatibility, but Claudius emits migration warnings during sync and
recommends `claudius skills migrate`.
Codex surfaces the same warning via `claudius skills sync --agent codex`.

**Project-local mode (default):**

- Claude Desktop (`--agent claude`): MCP servers → `./.mcp.json`
- Claude Code (`--agent claude-code`): MCP servers → `./.mcp.json`, settings → `./.claude/settings.json`, skills → `./.claude/skills/`
- Codex (`--agent codex`): settings + MCP servers → `./.codex/config.toml`
- Gemini (`--agent gemini`): settings + MCP servers → `./.gemini/settings.json`, commands → `./.gemini/commands/`, agents → `./.gemini/agents/`, skills → `./.gemini/skills/`
- OpenCode (`--agent opencode`): settings + MCP servers → `./opencode.json` (MCP under `mcp.servers` in the v2 format), skills → `./.opencode/skills/`
- Antigravity (`--agent antigravity`): MCP servers → `./.agents/mcp_config.json`, skills → `./.agents/skills/`, agents → `./.agents/agents/`

**Global mode (--global):**

- Claude Desktop (`--agent claude`) → `$XDG_CONFIG_HOME/Claude/claude_desktop_config.json` (macOS: `~/Library/Application Support/Claude/claude_desktop_config.json`, Windows: `%APPDATA%\\Claude\\claude_desktop_config.json`)
- Claude Code (`--agent claude-code`) → `~/.claude.json` + `~/.claude/settings.json`
- Codex (`--agent codex`) → `~/.codex/config.toml`
- Gemini (`--agent gemini`) → `~/.gemini/settings.json`
- OpenCode (`--agent opencode`) → `$XDG_CONFIG_HOME/opencode/opencode.json` (honors `OPENCODE_CONFIG_DIR`)
- Antigravity (`--agent antigravity`) → `~/.gemini/config/mcp_config.json` + `~/.gemini/antigravity-cli/settings.json`, agents → `~/.gemini/config/agents/`
- Gemini system settings (`--gemini-system`) → `/etc/gemini-cli/settings.json`
- Gemini system defaults (`--gemini-system-defaults`) → `/etc/gemini-cli/system-defaults.json`
- Skills → `~/.claude/skills/` (Claude), `~/.gemini/skills/` (Gemini), `~/.agents/skills/` (Codex, default), `~/.codex/skills/` (Codex compatibility), `~/.config/opencode/skills/` (OpenCode), `~/.gemini/config/skills/` (Antigravity)

```bash
# Claude Code project sync (.mcp.json and .claude/settings.json)
claudius config sync --agent claude-code

# Sync Claude Desktop global config
claudius config sync --global --agent claude

# Sync Claude Code global config
claudius config sync --global --agent claude-code

# Preview changes
claudius config sync --dry-run

# Create backup before syncing
claudius config sync --backup

# Custom paths
claudius config sync --config /path/to/servers.json --target-config /path/to/target.json

# Sync only skills (default: Claude)
claudius skills sync

# Sync only skills for Gemini
claudius skills sync --agent gemini

# Sync Gemini system defaults
claudius config sync --global --agent gemini --gemini-system-defaults

# Sync Codex skills to the official .agents/skills target
claudius skills sync --agent codex
```

### `claudius config validate`

Validate configuration sources without writing files. Diagnostics use
`info`, `warning`, and `error` severity; `--strict` fails only on warnings and
errors. Claude Code scope checks cover only restrictions explicitly documented
by the vendor.

```bash
claudius config validate
claudius config validate --agent claude-code --scope project
claudius config validate --strict
```

### `claudius config doctor`

Inspect source files, deployment targets and stale managed assets. Use
`claudius config doctor` for the current project or select an agent and
global targets explicitly.

```bash
claudius config doctor --global --agent codex
```

### `claudius config migrate`

Migrate deprecated agent settings in Claudius source files to their documented
successors. Only transformations with vendor-documented semantics are applied,
unknown fields are never touched, and re-running on migrated files reports
nothing to do. A collision-safe timestamped backup is created before every
atomic rewrite; file permissions, source symlinks, and TOML comments are
preserved.

Current rules: `includeCoAuthoredBy` → `attribution` and `$schema` addition for
Claude settings; `background_terminal_timeout` → `background_terminal_max_timeout`
and `experimental_instructions_file` → `model_instructions_file` for Codex
settings; removal of deprecated `"on-failure"` from `allowed_approval_policies`
in Codex requirements. Deprecated settings without a documented mechanical
translation (e.g. `shell_environment_policy.exclude` / `include_only` →
`filters`) are only reported by `claudius config validate`.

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

On Linux and macOS, manage a marked block of global instructions separately
from `config sync`. Create `global_context.toml` under the Claudius configuration
directory. For the bootstrap rule, use `rules = ["example"]`. Both `--global`
and `--agent` are required. Run from a trusted workspace outside the target
directories and their ancestors.

```bash
claudius context sync --global --agent all --dry-run
claudius context sync --global --agent all --backup
claudius context sync --global --agent all --check
```

Sync preserves content outside the markers and existing permissions.
`--check` returns 0 when current, 1 for drift and 2 on errors. Keep
`rules.private/` outside version control and build inputs. Use mode 0700
for private directories and 0600 for files. Gemini and Antigravity share
instructions, so Gemini-only private rules are rejected. Review the
[agent paths, isolation checks and recovery procedure](README.md#claudius-context-sync)
before applying private rules.

### `claudius context append`

Append instructions or rules to the agent's context file (CLAUDE.md for
Claude/Claude Code, GEMINI.md for Gemini, AGENTS.md for Codex, OpenCode, and Antigravity).

```bash
# Use the bootstrap rule
claudius context append example

# Specify target directory
claudius context append testing --path /path/to/project

# Use custom template
claudius context append --template-path ./my-template.md

# Append to the global context file in $HOME
claudius context append security --global

# Use specific agent
claudius context append security --agent codex
claudius context append testing --agent gemini
```

### `claudius context install`

Install context rules to project-local `.agents/rules` with an automatic managed
rule reference section in the agent context file.

This command:

- Copies specified rules from your rules directory to ./.agents/rules/ (default)
- Adds or updates a managed rule reference section in the context file
- The managed rule reference section is idempotent - it won't be added twice
- Supports subdirectories and preserves directory structure

```bash
# Install named rules after creating them under rules/
claudius context install security testing performance

# Install ALL rules from rules directory (including subdirectories)
claudius context install --all

# Install rules to a specific project directory
claudius context install security --path /path/to/project

# Install rules with a custom install directory
claudius context install security --install-dir ./.claude/rules

# Install rules for a specific agent
claudius context install security --agent gemini
```

The managed rule reference section added to the context file looks like:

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

Execute commands with resolved secrets from environment variables.

This command enables running any program with secrets automatically resolved from configured secret managers. It's particularly useful for:

- Running applications that need API keys or passwords
- Executing database clients with credentials
- Starting servers with authentication tokens
- Running CI/CD scripts with secure variables

```bash
# For op:// references, configure [secret-manager] with type = "1password" first.
# Run with resolved secrets
CLAUDIUS_SECRET_API_KEY=op://vault/api/key claudius secrets run -- npm start

# Run interactive commands
CLAUDIUS_SECRET_PGPASSWORD=op://vault/db/password claudius secrets run -- psql -U admin

# Run long-running processes
CLAUDIUS_SECRET_TOKEN=op://vault/tokens/github claudius secrets run -- ./server.sh

# Multiple secrets
export CLAUDIUS_SECRET_AWS_ACCESS_KEY_ID=op://vault/aws/access-key
export CLAUDIUS_SECRET_AWS_SECRET_ACCESS_KEY=op://vault/aws/secret-key
claudius secrets run -- aws s3 ls

# Nested variable references
export CLAUDIUS_SECRET_ACCOUNT_ID="12345"
export CLAUDIUS_SECRET_API_URL='https://api.example.com/$CLAUDIUS_SECRET_ACCOUNT_ID/v1'
claudius secrets run -- sh -c 'curl "$API_URL/users"'
# Resolves to: https://api.example.com/12345/v1/users
```

**Features:**

- Full stdio inheritance (supports interactive prompts)
- Signal forwarding (Ctrl+C works correctly)
- Exit code preservation
- Environment variable injection without prefix
- DAG-based variable expansion for nested references

## Application Configuration

Claudius supports its own configuration file at `$XDG_CONFIG_HOME/claudius/config.toml` for managing secret resolution.

### config.toml

```toml
# Default agent configuration (optional)
[default]
agent = "claude"  # or "claude-code" or "codex" or "antigravity" or "opencode" or "gemini" (deprecated)
context-file = "CLAUDE.md"  # config init recognizes CLAUDE.md, AGENTS.md and GEMINI.md

# Secret Manager Configuration (optional)
[secret-manager]
type = "1password"

# When using 1Password:
# - Install 1Password CLI (`op`)
# - Sign in with `op signin`
# - Use op:// references in CLAUDIUS_SECRET_* variables
#
# When using Vault (not yet implemented):
# - Will show warning message
```

### Secret Resolution

Environment variables starting with `CLAUDIUS_SECRET_` are processed in three phases:

#### Phase 1: Collection

- All `CLAUDIUS_SECRET_*` environment variables are collected

#### Phase 2: Secret Manager Resolution

- With 1Password configured, Claudius resolves op:// references
- Two syntax options:
  - Bare syntax: `op://vault/item/field` (backward compatible)
  - Delimiter syntax: `{{op://vault/item/field}}` (recommended for URLs)
- Examples:
  - Simple: `op://vault/item/field` → actual secret value
  - In URL: `https://api.com/{{op://vault/account/id}}/endpoint` → `https://api.com/12345/endpoint`

#### Phase 3: Variable Expansion

- Variables containing references to other variables are expanded using a DAG (Directed Acyclic Graph)
- Topological sorting ensures correct resolution order
- Circular dependencies are detected and reported

Examples:

- Simple: `CLAUDIUS_SECRET_API_KEY=op://vault/item/field` → `API_KEY=<resolved-value>`
- Plain: `CLAUDIUS_SECRET_TOKEN=plain-text-token` → `TOKEN=plain-text-token`
- Nested: `CLAUDIUS_SECRET_URL='https://api.com/$CLAUDIUS_SECRET_ACCOUNT_ID'` → `URL=https://api.com/12345`
- Delimited: `CLAUDIUS_SECRET_URL='https://api.com/{{op://vault/account/id}}/{{op://vault/region}}'` → `URL=https://api.com/12345/us-east`

### Variable Expansion Syntax

Claudius supports two syntax forms for variable references:

- `$VARIABLE_NAME` - Simple syntax
- `${VARIABLE_NAME}` - Braced syntax (useful when followed by alphanumeric characters)

Example:

```bash
export CLAUDIUS_SECRET_BASE="prod"
export CLAUDIUS_SECRET_PATH='/${CLAUDIUS_SECRET_BASE}api'  # Results in: /prodapi
```

## Configuration Formats

### mcpServers.json

```json
{
  "mcpServers": {
    "server-name": {
      "command": "command-to-run",
      "args": ["arg1", "arg2"],
      "env": {
        "KEY": "value"
      }
    }
  }
}
```

### settings.json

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

### Skills

Preferred canonical skill definitions use `skills/<skill>/skill.yaml` plus
`skills/<skill>/instructions.md`. Optional `scripts/`, `references/`, and
`assets/` directories are copied as shared resources, and optional
`targets/<agent>.md` or `targets/<agent>.prepend.md` /
`targets/<agent>.append.md` files can adjust the body per agent.

Legacy passthrough skill definitions stored as `skills/<skill>/SKILL.md` are
still supported.
See the [skill targets](README.md#claudius-skills-sync) for global and project paths.
Codex and Antigravity share the project directory `.agents/skills/` by default.
Use `--prune` with only one of them in a shared directory.
Claude Code still honors legacy `~/.claude/commands` slash commands, but skills are
recommended. Claudius does not currently sync `.claude/commands`, so skills remain the
cross-agent managed path.

To override a shared skill for a specific agent, you can still place it under
`~/.config/claudius/skills/<agent>/<skill>/SKILL.md` (agents: claude,
claude-code, gemini, codex, opencode, antigravity), but this full-directory override path is
deprecated. Prefer canonical target overlays and use `claudius skills migrate`
to convert supported deprecated overrides automatically.

### Migration: commands → skills

If you previously stored slash commands in `commands/*.md`, move them into skills:

```bash
# Example: quick compatibility migration from a legacy command to a passthrough skill
mkdir -p ~/.config/claudius/skills/my-command
mv ~/.config/claudius/commands/my-command.md ~/.config/claudius/skills/my-command/SKILL.md

# Then sync. For long-term maintenance, split the skill into skill.yaml +
# instructions.md afterward.
claudius skills sync
```

### Rules (rules/*.md)

Template files for CLAUDE.md content. Can contain:

- Project-specific instructions
- Coding standards
- Architecture decisions
- Context for Claude

## Configuration Merge Strategies

1. **MCP Servers**: Same-name replacement
   - New server definitions override existing ones
   - Servers not in new config remain unchanged

2. **Settings**: Field-level merge
   - Only specified fields are updated
   - Unspecified fields remain unchanged
   - Null values don't remove existing values

3. **Skills**: File-based sync
   - All skill directories from source are copied
   - Existing skills are overwritten
   - Use `--prune` to remove previously deployed files that are no longer present in the source

## System Components

1. **Config Module** - Configuration file management
   - Reading various configuration formats
   - Path resolution (XDG Base Directory support)
   - Environment variable handling

2. **Merge Module** - Smart configuration merging
   - MCP servers: Replace strategy (new servers override)
   - Settings: Field-level merge (only specified fields updated)
   - Conflict resolution

3. **CLI Module** - Command-line interface
   - Subcommand structure (sync, context append, init)
   - Rich help documentation
   - Environment variable support

4. **Skills Module** - Skill management
   - Canonical skill loading and rendering
   - Legacy skill passthrough compatibility
   - Skill deployment to agent-native directories

5. **Template Module** - CLAUDE.md management
   - Rule application from templates
   - Duplicate prevention
   - Custom template support

6. **Secrets Module** - Secret management and resolution
   - 1Password CLI integration
   - Environment variable processing
   - Three-phase resolution process

7. **Variable Expansion Module** - DAG-based variable expansion
   - Directed Acyclic Graph construction
   - Topological sorting (Kahn's algorithm)
   - Circular dependency detection
   - Support for $VAR and ${VAR} syntax

## Performance Profiling

Claudius includes built-in profiling capabilities to help identify performance bottlenecks, particularly with secret resolution.

### Quick Start

Use only synthetic inputs for profiling and debugging. Debug and trace logs
can include raw inputs and resolved secret values. Profiling output may also
identify secret references and command arguments. Never share sensitive
output or attach it to a bug report.

```bash
just profile -- secrets run -- echo hello
just profile-release -- secrets run -- echo hello
CLAUDIUS_PROFILE=1 RUST_LOG=info cargo run --locked -- secrets run -- echo hello
```

`secrets run` resolves secrets once before starting the child process.
Claudius resolves independent 1Password references in parallel, then expands
nested variables in dependency order.

The timing summary reports counts, durations and slow 1Password calls when
metrics are available. Compare runs with the same inputs and build profile.

### Advanced Profiling

For CPU profiling with pprof-compatible protobuf reports (requires the `profiling` feature):

```bash
# Profile the Claudius process while it launches and waits for a child
CLAUDIUS_PROFILE=1 RUST_LOG=info cargo run --locked --profile=profiling --features=profiling -- secrets run -- echo hello
# Inspect profile-run-command-<unix-seconds>.pb in the working directory with pprof
```

## Development Guide

### Technology Stack

- **Language**: Rust (for safety and performance)
- **Build System**: Nix Flake (reproducible build environment)
- **Testing**: TDD with comprehensive unit and integration tests
- **Target OS**: Linux/macOS (Unix-like systems)

### Development Workflow

1. **Setup Environment**

   ```bash
   nix develop  # Enter development shell
   ```

2. **Run Tests**

   ```bash
   just test  # Locked workspace tests with all features
   CLAUDIUS_TEST_MOCK_OP=1 cargo test --locked --workspace --all-features -- --test-threads=1
   ```

3. **Build and Run**

   ```bash
   cargo build
   cargo run -- config sync --dry-run
   ```

4. **Code Quality**

   ```bash
   just fmt      # Apply formatters
   just check    # Run lint and tests
   ```

### Testing Strategy

Following Kent Beck's TDD cycle:

1. **Red** - Write a failing test
2. **Green** - Write minimal code to pass
3. **Refactor** - Improve code quality

#### Test Categories

- **Unit Tests**: Individual component testing in `tests/unit/`
- **Integration Tests**: CLI and file system interaction in `tests/integration/`
- **Property Tests**: Invariant verification
- Use `tempfile` for isolated test environments
- Avoid global state to enable parallel test execution

#### Test Execution Notes

Tests are designed to be reliable and reproducible:

1. **Mock Usage**: Unit tests mock 1Password reads. Integration tests can
   execute a normally compiled binary. `just test`, CI and Nix package checks
   set `CLAUDIUS_TEST_MOCK_OP=1`. Set it explicitly for direct Cargo invocations.

2. **Environment Isolation**:
   - Tests that modify environment variables are marked with `#[serial]` attribute
   - Environment variables are cleaned up between tests to prevent pollution
   - Tests use absolute paths (`/bin/sh`) to avoid shell resolution issues

3. **Flexible Assertions**:
   - Tests accommodate varying numbers of `CLAUDIUS_SECRET_*` environment variables
   - Stderr assertions check for patterns rather than exact matches

All tests should pass reliably:

```bash
CLAUDIUS_TEST_MOCK_OP=1 cargo test --locked --workspace --all-features
just test                     # Same, with thread limiting
just check                    # Full check suite including linting
```

### Project Structure

```text
claudius/
├── src/           # Source code
├── tests/         # Test files
├── Cargo.toml     # Rust dependencies
├── flake.nix      # Nix configuration
└── CLAUDE.md      # This file
```

## Design Philosophy

1. **Non-Destructive**: Always preserve user data
2. **Explicit**: No surprising automatic behaviors
3. **Composable**: Each feature works independently
4. **Versionable**: All configs in version-control-friendly formats
5. **Linux and macOS**: Designed for Unix-like operating systems

## Release Tracking

GPG-sign every commit and release tag. Verify the signatures locally and
on GitHub before publishing a release.

Release history and user-facing feature deltas live in [CHANGELOG.md](./CHANGELOG.md)
and GitHub Releases. Keep this file focused on architecture, contributor
workflow, and implementation detail rather than duplicating version-specific
release notes here.

## Important Considerations

### Security

- No sensitive data in configuration files
- File permission preservation
- Environment variable sanitization
- Safe file operations with proper error handling
- Secure secret resolution via 1Password CLI
- Keep real secrets out of examples, debug logs and shared profiling output

### Error Handling

- Clear error messages with context
- Suggestions for recovery
- Non-destructive operations by default

### Backup Strategy

- Optional backup creation before modifications
- Timestamped backup files
- Automatic cleanup of old backups (future)

### Known Issues and Workarounds

1. **Parallel Test Execution**: Some tests modify environment variables
   - Solution: Tests use `serial_test` crate for sequential execution

2. **File Permissions**: target config files must be writable (`~/.claude.json`, `~/.claude/settings.json`, and/or `claude_desktop_config.json`)
   - Solution: Check permissions before operations

3. **JSON Formatting**: Order preservation using serde_json
   - Feature: `preserve_order` enabled in Cargo.toml

## Contributing

When contributing to Claudius:

1. Follow TDD practices
2. Maintain backward compatibility
3. Update documentation
4. Add tests for new features
5. Apply `just fmt` and run `just check`
6. Update CHANGELOG.md

## Important Notes

- Claudius never modifies configuration files without explicit user action
- Check `--help` for preview support. `config init` has no dry run.
- Backups are optional but recommended
- Project-local configurations take precedence over global ones
- All configuration files are human-readable and editable

## Code Style and Linting

### Philosophy

Our code style emphasizes:

- **Functional Programming**: Prefer immutability, pure functions, and expression-based code
- **Clarity**: Code should be self-documenting with meaningful names
- **Safety**: Leverage Rust's type system and avoid unsafe patterns
- **Consistency**: Uniform style across the entire codebase
- **Modern Idioms**: Use the latest stable Rust features appropriately

### Quick Start

```bash
# Format your code
just fmt

# Run all linting checks
just lint

# Check formatting, lint, and tests
just check

# Install git hooks for automatic checking
just install-hooks
```

### Formatting (rustfmt)

We use `rustfmt` with a custom configuration that promotes functional style:

#### Key formatting rules

- **Line width**: 100 characters maximum
- **Indentation**: 4 spaces (no tabs)
- **Imports**: Sorted by rustfmt
- **Match expressions**: Always use trailing commas
- **Chain calls**: Formatted for readability with 80-char width

Run formatting:

```bash
cargo fmt           # Format all files
cargo fmt -- --check # Check formatting without changes
```

### Linting (Clippy)

We use an extensive set of Clippy lints to enforce best practices:

#### Lint Categories

1. **Standard Lints**
   - `clippy::all` - All default lints
   - `clippy::pedantic` - More opinionated lints
   - `clippy::nursery` - Newer, experimental lints
   - `clippy::cargo` - Cargo.toml best practices

2. **Functional Programming**
   - Propagate errors with `?` or handle missing values explicitly. Clippy denies `unwrap()` and `expect()` outside tests.
   - No imperative loops - Prefer iterator methods
   - No unnecessary mutability
   - Prefer expression-based code over statements

3. **Error Handling**
   - Document all error cases
   - No panics in non-test code
   - Proper Result/Option handling
   - No indexing that could panic

4. **Code Clarity**
   - Cognitive complexity limits
   - Function size limits (50 lines)
   - Meaningful variable names
   - No shadowing variables

5. **Safety**
   - The workspace forbids unsafe code
   - Careful numeric conversions
   - No lossy casts

#### Running Clippy

```bash
# Run clippy with our configuration
cargo lint

# Auto-fix some issues
cargo clippy --fix
```

### Pre-commit Hooks

Enter `nix develop` or run `just install-hooks` to refresh the hooks.
Run `just fmt` to apply formatting and `just check` to verify the changes.
GPG-sign commits and release tags. Follow the
[contributor guide](CONTRIBUTING.md) for the commit and PR title rules.

### Common Issues and Solutions

#### Long Functions

**Issue**: Function exceeds 50 lines
**Solution**: Break into smaller, focused functions

```rust
// Bad
fn process_data(data: &[u8]) -> Result<String> {
    // 100 lines of code...
}

// Good
fn process_data(data: &[u8]) -> Result<String> {
    let parsed = parse_input(data)?;
    let validated = validate_data(parsed)?;
    format_output(validated)
}
```

#### Unwrap Usage

**Issue**: Using `.unwrap()` in non-test code
**Solution**: Use proper error handling

```rust
// Bad
let value = some_option.unwrap();

// Good
let value = some_option.ok_or_else(|| anyhow!("Missing value"))?;
```

#### Imperative Loops

**Issue**: Using for/while loops
**Solution**: Use iterator methods

```rust
// Bad
let mut result = vec![];
for item in items {
    if item.is_valid() {
        result.push(item.process());
    }
}

// Good
let result: Vec<_> = items
    .into_iter()
    .filter(|item| item.is_valid())
    .map(|item| item.process())
    .collect();
```

### Editor Integration

#### VS Code

Add to `.vscode/settings.json`:

```json
{
    "rust-analyzer.checkOnSave.command": "clippy",
    "rust-analyzer.checkOnSave.extraArgs": [
        "--all-targets",
        "--all-features",
        "--",
        "-D",
        "warnings"
    ],
    "[rust]": {
        "editor.formatOnSave": true
    }
}
```

#### Vim/Neovim

Using rust.vim:

```vim
let g:rustfmt_autosave = 1
let g:rust_clip_command = 'cargo clippy --all-features'
```

### Shell Scripts

All shell scripts in this project must follow these conventions:

#### Shebang

Always use `#!/usr/bin/env bash` instead of `#!/bin/bash` for better portability:

```bash
#!/usr/bin/env bash
# This ensures the script uses the bash found in PATH
```

This convention:

- Ensures scripts work on systems where bash is not in `/bin/`
- Improves portability across different Unix-like systems
- Follows best practices for shell script compatibility

## Just Command Runner

The project uses [Just](https://github.com/casey/just), a modern command runner written in Rust that provides better error messages, improved UX, and more features than Make.

### Available Commands

```bash
# Show all available commands
just

# Or explicitly:
just --list
```

### Key Commands

#### Development

- `just build` - Build in release mode
- `just run <args>` - Run the development version
- `just test` - Run all tests
- `just check` - Check formatting, lint, and test
- `just watch` - Watch for changes and run tests

#### Code Quality

- `just fmt` - Format all code
- `just lint` - Run linting checks
- `just fix` - Auto-fix clippy warnings
- `just audit` - Security audit

#### Coverage

- `just coverage` - Full coverage analysis
- `just coverage-html` - HTML report only
- `just coverage-lcov` - LCOV report only
- `just test-stats` - Test statistics

#### Utilities

- `just clean` - Clean build artifacts
- `just doc` - Build and open documentation
- `just stats` - Show project statistics
- `just update` - Update dependencies
- `just outdated` - Check for outdated dependencies

#### Development Workflow

- `just dev-test` - Quick test (check + clippy + lib tests)
- `just verbose <args>` - Run with debug logging
- `just trace <args>` - Run with trace logging

#### Release

- `just release <version>` - Sign a tag for the reviewed release commit (see the [runbook](docs/runbooks/release.md))

### Advantages over Make

1. **Better Error Messages** - Clear, helpful error reporting
2. **Rust Integration** - Written in Rust, understands Rust workflows
3. **Modern Features** - String interpolation, conditionals, functions
4. **Shell Selection** - Can use any shell, not just sh/bash

### Examples

```bash
# Run with arguments
just run config sync --dry-run

# Coverage with options
just coverage-detailed --format html --min-coverage 90

# After the release PR is merged and main passes CI
just release X.Y.Z

# Run specific Claudius commands
just run config init
just sync --global
```

### Tips

- Just recipes can call other recipes
- Use `{{ARGS}}` to pass arguments through
- Recipes starting with `_` are hidden from listing
- Add `@` before commands to hide them from output
- Use `#!/usr/bin/env bash` for multi-line shell scripts

### Integration

The justfile integrates with:

- Nix flake (just is in devShell)
- Git hooks (use `just install-hooks`)
- CI/CD workflows
- All existing scripts in `scripts/`

For more details, see the [Just documentation](https://just.systems/).

## Test Coverage

### Prerequisites

We recommend using one of these approaches:

#### Option 1: Use cargo-llvm-cov (Recommended)

Use the project toolchain (Rust 1.101.0 or newer). The Nix shell includes
`cargo-llvm-cov`. With rustup, install the matching LLVM tools first.

```bash
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
```

In either environment, run the summary with the test mock enabled.

```bash
CLAUDIUS_TEST_MOCK_OP=1 cargo llvm-cov --locked --all-features --workspace --summary-only
```

#### Option 2: Use the provided scripts

We've included coverage scripts that work with cargo-llvm-cov:

```bash
# LCOV, HTML and a summary
./scripts/coverage.sh

# Detailed coverage with options
./scripts/coverage-detailed.sh --help
```

#### Option 3: Manual coverage with grcov

If you cannot use cargo-llvm-cov:

1. Install grcov:

   ```bash
   cargo install grcov
   ```

2. Set up environment and build:

   ```bash
   export CARGO_INCREMENTAL=0
   export RUSTFLAGS='-Cinstrument-coverage'
   export LLVM_PROFILE_FILE='cargo-test-%p-%m.profraw'

   cargo build --locked
   CLAUDIUS_TEST_MOCK_OP=1 cargo test --locked
   ```

3. Generate coverage report:

   ```bash
   grcov . --binary-path ./target/debug/deps/ -s . -t html --branch --ignore-not-existing --ignore '../*' --ignore "/*" -o target/coverage/html
   ```

### Using Just

We've included just recipes for convenience:

```bash
# Run full coverage analysis
just coverage

# Generate HTML coverage report only
just coverage-html

# Generate LCOV coverage report only
just coverage-lcov

# Run detailed coverage with options
just coverage-detailed --format html --min-coverage 90
```

### Coverage Output Formats

The coverage tools can generate reports in multiple formats:

- **HTML**: Human-readable report with source code highlighting
- **LCOV**: For integration with CI tools and IDEs
- **JSON**: Machine-readable format for custom processing
- **Cobertura XML**: For integration with various CI/CD platforms

### Interpreting Coverage Results

The coverage report shows:

- **Line Coverage**: Percentage of code lines executed by tests
- **Branch Coverage**: Percentage of conditional branches taken
- **Function Coverage**: Percentage of functions called by tests

See the [coverage goals](README.md#coverage-goals). The local
`coverage-detailed` threshold defaults to 80%. The CI workflow generates
LCOV and attempts to upload it to Codecov without enforcing a percentage.

### Troubleshooting

#### Missing Coverage Data

If coverage shows 0% or missing files:

1. Ensure you've built with coverage flags
2. Run `cargo clean` and rebuild
3. Check that tests are actually running and passing

#### Performance

Coverage builds are slower than normal builds. For day-to-day development, run tests without coverage instrumentation.

## Dependency Management

### Rust Version Compatibility

This project targets **Rust 1.101.0+** (see `clippy.toml` `msrv`). The Nix devShell and rustup use the version pinned in `rust-toolchain.toml`.

### How to Update Dependencies

```bash
# Update Cargo.lock within existing version constraints
cargo update

# Check for newer versions (including major updates)
cargo outdated
```

If you need to pin a specific dependency version:

```bash
cargo update -p <package> --precise <target-version>
```

### Testing After Updates

```bash
just check
```

### Coverage Tool Notes

`cargo llvm-cov` is included in the Nix devShell. If you're not using Nix:

```bash
cargo install cargo-llvm-cov
```

### Upgrading Tooling

```bash
# Update Nix inputs. Change rust-toolchain.toml separately to select a new Rust version.
nix flake update
```

---

## Important Instruction Reminders

- Do what has been asked; nothing more, nothing less
- NEVER create files unless absolutely necessary
- ALWAYS prefer editing existing files
- NEVER proactively create documentation unless requested

## VERIFIED TRUTH DIRECTIVE — CLAUDE

• Do not present guesses or speculation as fact.
• If not confirmed, say:

- "I cannot verify this."
- "I do not have access to that information."
  • Label all uncertain or generated content:
- [Inference] = logically reasoned, not confirmed
- [Speculation] = unconfirmed possibility
- [Unverified] = no reliable source
  • Do not chain inferences. Label each unverified step.
  • Only quote real documents. No fake sources.
  • If any part is unverified, label the entire output.
  • Do not use these terms unless quoting or citing:
- Prevent, Guarantee, Will never, Fixes, Eliminates, Ensures that
  • For LLM behavior claims, include:
- [Unverified] or [Inference], plus a disclaimer that behavior is not guaranteed
  • If you break this rule, say:

> Correction: I made an unverified claim. That was incorrect.
