#![allow(missing_docs)]

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser};
#[cfg(feature = "profiling")]
use claudius::profiling::profile_report;
use claudius::{
    agent_paths,
    app_config::AppConfig,
    asset_sync::SyncBehavior,
    bootstrap,
    cli::{self, Cli},
    config::{reader, Config},
    doctor::{render_report, run_doctor, DoctorOptions},
    secrets::SecretResolver,
    skills,
    sync_operations::{
        determine_agent, handle_backup, handle_dry_run, merge_all_configs,
        print_supporting_assets_dry_run, read_configurations, sync_supporting_assets,
        write_configurations, AgentContext, CodexGlobalSyncOptions, ReadConfigResult,
        SupportingAssetSyncReport,
    },
    template::{
        append_rules_to_context_file, append_template_to_context_file, ensure_rules_directory,
    },
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tracing::{debug, error, info, warn, Level};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

fn main() -> Result<()> {
    let cli = Cli::parse();

    initialize_tracing(cli.debug, cli.trace);

    let log_app_config_warnings = !matches!(
        cli.command.as_ref(),
        Some(cli::Commands::Config(cli::ConfigCommands::Validate(_)))
    );
    let app_config = match load_and_log_config(log_app_config_warnings) {
        Err(_)
            if matches!(
                cli.command,
                Some(cli::Commands::Context(cli::ContextCommands::Sync(_)))
            ) =>
        {
            eprintln!("Context sync failed: cannot load config.toml");
            std::process::exit(2)
        },
        result => result?,
    };

    if cli.list_commands {
        print_available_commands();
        return Ok(());
    }

    let Some(command) = cli.command else {
        Cli::command().print_help().context("failed to print top-level help")?;
        println!();
        return Ok(());
    };

    dispatch_command(command, app_config.as_ref())
}

/// Initialize tracing with the specified debug/trace flags
fn initialize_tracing(debug: bool, trace: bool) {
    let log_level = if trace {
        Level::TRACE
    } else if debug {
        Level::DEBUG
    } else {
        Level::WARN
    };

    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(EnvFilter::builder().with_default_directive(log_level.into()).from_env_lossy())
        .init();

    // Only log profiling mode if debug is enabled
    if debug && std::env::var("CLAUDIUS_PROFILE").is_ok() {
        info!("Profiling mode enabled (CLAUDIUS_PROFILE is set)");
    }
}

/// Load application configuration and log its status
fn load_and_log_config(log_app_config_warnings: bool) -> Result<Option<AppConfig>> {
    let app_config = AppConfig::load().context("Failed to load app configuration")?;

    if let Some(ref config) = app_config {
        debug!("Loaded app configuration from: {}", AppConfig::config_path()?.display());

        if let Some(ref secret_manager) = config.secret_manager {
            debug!("Secret manager configured: {:?}", secret_manager.manager_type);
        }

        if log_app_config_warnings {
            for warning in claudius::validation::validate_app_config(config).diagnostics {
                warn!("{warning}");
            }
        }
    } else {
        debug!("No app configuration file found at: {}", AppConfig::config_path()?.display());
    }

    Ok(app_config)
}

/// Resolve and inject secrets from environment variables for `secrets run`.
fn resolve_and_inject_secrets(app_config: Option<&AppConfig>) -> Result<()> {
    let secret_manager_config = app_config.and_then(|c| c.secret_manager.clone());
    let resolver = SecretResolver::new(secret_manager_config);

    let resolved_vars = resolver.resolve_env_vars()?;
    if !resolved_vars.is_empty() {
        debug!("Resolved {} secret(s) from environment variables", resolved_vars.len());
        for key in resolved_vars.keys() {
            debug!("  - {} (from CLAUDIUS_SECRET_{})", key, key);
        }
        SecretResolver::inject_env_vars(resolved_vars);
    }

    Ok(())
}

/// Dispatch to the appropriate command handler
fn dispatch_command(command: cli::Commands, app_config: Option<&AppConfig>) -> Result<()> {
    match command {
        cli::Commands::Config(subcommand) => match subcommand {
            cli::ConfigCommands::Init(args) => run_init(args.force, app_config),
            cli::ConfigCommands::Sync(args) => run_config_sync(args, app_config),
            cli::ConfigCommands::Validate(args) => run_config_validate(args, app_config),
            cli::ConfigCommands::Doctor(args) => run_config_doctor(args),
            cli::ConfigCommands::Migrate(args) => run_config_migrate(args, app_config),
        },
        cli::Commands::Skills(subcommand) => match subcommand {
            cli::SkillsCommands::Sync(args) => run_sync_skills(args, app_config),
            cli::SkillsCommands::Validate(args) => run_validate_skills(args),
            cli::SkillsCommands::Migrate(args) => run_migrate_skills(args),
            cli::SkillsCommands::Render(args) => run_render_skills(&args, app_config),
        },
        cli::Commands::Context(subcommand) => match subcommand {
            cli::ContextCommands::Sync(args) => run_context_sync(&args),
            cli::ContextCommands::Append(args) => run_append_context(
                args.rule,
                args.path,
                args.template_path,
                args.global,
                args.agent,
                app_config,
            ),
            cli::ContextCommands::Install(args) => run_install_context(
                args.rules,
                args.all,
                args.path,
                args.agent,
                args.install_dir,
                app_config,
            ),
            cli::ContextCommands::List(args) => run_list_context(args, app_config),
        },
        cli::Commands::Secrets(subcommand) => match subcommand {
            cli::SecretsCommands::Run(args) => run_command(&args.command, app_config),
        },
    }
}

fn print_available_commands() {
    let root = Cli::command();
    println!("Available commands:");
    for subcommand in root.get_subcommands() {
        let name = subcommand.get_name();
        let about = subcommand
            .get_about()
            .or_else(|| subcommand.get_long_about())
            .map_or_else(|| String::from("(no description)"), std::string::ToString::to_string);
        println!("  {:<10} {}", name, about.trim());

        let nested: Vec<String> =
            subcommand.get_subcommands().map(|child| child.get_name().to_string()).collect();
        if !nested.is_empty() {
            println!("    subcommands: {}", nested.join(", "));
        }
    }
    println!();
    println!("Use `claudius <command> --help` for detailed usage.");
}

fn run_init(force: bool, app_config: Option<&AppConfig>) -> Result<()> {
    // Always use the default config directory (not project-local)
    let config = Config::new(true)?;
    let config_dir = config
        .mcp_servers_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Failed to determine config directory"))?;

    println!("Bootstrapping Claudius configuration at: {}", config_dir.display());

    // Get default context file from config if available
    let default_context = app_config
        .and_then(|c| c.default.as_ref())
        .and_then(|d| d.context_file.clone().or_else(|| Some(get_agent_context_filename(d.agent))));

    // Get current working directory for context file creation
    let current_dir = std::env::current_dir().context("Failed to get current directory")?;

    match bootstrap::bootstrap_config_with_context(
        config_dir,
        &current_dir,
        force,
        default_context.as_deref(),
    ) {
        Ok(()) => {
            println!("Claudius configuration bootstrapped successfully!");
            println!();
            println!("Next steps:");
            println!("  1. Edit configuration files in: {}", config_dir.display());
            println!("  2. Run 'claudius config sync' to apply your configuration");
            println!("  3. Run 'claudius skills sync' to publish skills when needed");
            Ok(())
        },
        Err(e) => {
            error!("Failed to bootstrap configuration: {e:#}");
            std::process::exit(1);
        },
    }
}

fn run_sync_skills(args: cli::SkillsSyncArgs, app_config: Option<&AppConfig>) -> Result<()> {
    let cli::SkillsSyncArgs { global, agent, enable_codex_skills, dry_run, prune } = args;

    let effective_agent = determine_agent(agent, app_config);

    if effective_agent == Some(claudius::app_config::Agent::Codex) && enable_codex_skills {
        println!("Warning: --enable-codex-skills is deprecated and no longer required.");
    }

    let config = Config::new_with_agent(global, effective_agent)?;
    let source_set =
        skills::collect_claudius_skill_source_set(config.config_root_dir()?, config.agent)?;

    if source_set.includes_legacy_commands {
        println!(
            "Legacy commands directory detected; syncing skills from {}",
            config.config_root_dir()?.join("commands").display()
        );
    }
    for warning in &source_set.warnings {
        println!("Warning: {warning}");
    }

    let skill_targets = determine_skill_sync_targets(&config)?;
    let reports = skill_targets
        .iter()
        .map(|target_dir| {
            skills::sync_skill_mappings_with_options(
                &source_set.mappings,
                target_dir,
                SyncBehavior { dry_run, prune },
            )
        })
        .collect::<Result<Vec<_>>>()?;

    print_skill_sync_result(&reports, dry_run);
    Ok(())
}

fn run_validate_skills(args: cli::SkillsValidateArgs) -> Result<()> {
    let config_dir = Config::get_config_dir().context("Failed to determine Claudius config dir")?;
    let report = skills::validate_claudius_skill_sources(&config_dir, args.agent)?;

    println!("Skills validation succeeded for {}", config_dir.display());

    if report.warnings.is_empty() {
        println!("No skill warnings detected.");
        return Ok(());
    }

    println!("Warnings:");
    for warning in &report.warnings {
        println!("  - {warning}");
    }

    if args.strict {
        anyhow::bail!(
            "Skills validation produced {} warning(s) under --strict",
            report.warnings.len()
        );
    }

    Ok(())
}

fn run_migrate_skills(args: cli::SkillsMigrateArgs) -> Result<()> {
    let config_dir = Config::get_config_dir().context("Failed to determine Claudius config dir")?;
    let report = skills::migrate_deprecated_agent_overrides(&config_dir, args.agent, args.dry_run)?;

    if report.migrated_overrides.is_empty() {
        println!(
            "No deprecated full override skill directories found under {}",
            config_dir.display()
        );
        return Ok(());
    }

    if args.dry_run {
        println!(
            "Dry-run: would migrate {} deprecated full override skill director(ies).",
            report.migrated_overrides.len()
        );
    } else {
        println!(
            "Migrated {} deprecated full override skill director(ies).",
            report.migrated_overrides.len()
        );
    }

    println!("Overrides:");
    for override_path in &report.migrated_overrides {
        println!("  - {override_path}");
    }

    println!("Updated files:");
    for path in &report.updated_files {
        println!("  - {}", path.display());
    }

    println!("Removed directories:");
    for path in &report.removed_directories {
        println!("  - {}", path.display());
    }

    Ok(())
}

fn run_render_skills(args: &cli::SkillsRenderArgs, app_config: Option<&AppConfig>) -> Result<()> {
    let effective_agent = determine_agent(args.agent, app_config);
    let config_dir = Config::get_config_dir().context("Failed to determine Claudius config dir")?;
    let source_set = skills::collect_claudius_skill_source_set(&config_dir, effective_agent)?;

    for warning in &source_set.warnings {
        println!("Warning: {warning}");
    }

    let report = skills::sync_skill_mappings_with_options(
        &source_set.mappings,
        &args.output,
        SyncBehavior { dry_run: false, prune: args.prune },
    )?;

    println!(
        "Rendered {} skill(s) for {} into {}",
        report.synced_skills.len(),
        effective_agent.map_or("claude", |agent| match agent {
            claudius::app_config::Agent::Claude => "claude",
            claudius::app_config::Agent::ClaudeCode => "claude-code",
            claudius::app_config::Agent::Codex => "codex",
            claudius::app_config::Agent::Gemini => "gemini",
            claudius::app_config::Agent::OpenCode => "opencode",
            claudius::app_config::Agent::Antigravity => "antigravity",
        }),
        report.target_dir.display(),
    );

    if !report.pruned_files.is_empty() {
        println!("Pruned {} stale rendered file(s).", report.pruned_files.len());
    }

    Ok(())
}

fn determine_skill_sync_targets(config: &Config) -> Result<Vec<std::path::PathBuf>> {
    let mut targets = vec![config.skills_target_dir.clone()];

    if let Some(compat_target) = config.codex_compat_skills_target_dir()? {
        if !targets.contains(&compat_target) {
            targets.push(compat_target);
        }
    }

    Ok(targets)
}

fn run_config_sync(args: cli::ConfigSyncArgs, app_config: Option<&AppConfig>) -> Result<()> {
    let options = build_sync_options(args, app_config)?;
    run_sync(&options, app_config)
}

#[derive(Debug, Clone, Copy)]
struct SyncFlagSet {
    scope: Option<claudius::app_config::ClaudeCodeScope>,
    codex_requirements: bool,
    codex_managed_config: bool,
    gemini_system: bool,
    gemini_system_defaults: bool,
}

impl SyncFlagSet {
    fn validate(self, effective_agent: Option<claudius::app_config::Agent>) -> Result<()> {
        if self.scope.is_some() && effective_agent != Some(claudius::app_config::Agent::ClaudeCode)
        {
            anyhow::bail!("--scope is only supported with --agent claude-code");
        }

        if self.codex_requirements && effective_agent != Some(claudius::app_config::Agent::Codex) {
            anyhow::bail!("--codex-requirements is only supported with --agent codex");
        }

        if self.codex_managed_config && effective_agent != Some(claudius::app_config::Agent::Codex)
        {
            anyhow::bail!("--codex-managed-config is only supported with --agent codex");
        }

        if self.gemini_system && effective_agent != Some(claudius::app_config::Agent::Gemini) {
            anyhow::bail!("--gemini-system is only supported with --agent gemini");
        }

        if self.gemini_system_defaults
            && effective_agent != Some(claudius::app_config::Agent::Gemini)
        {
            anyhow::bail!("--gemini-system-defaults is only supported with --agent gemini");
        }

        if self.gemini_system && self.gemini_system_defaults {
            anyhow::bail!("--gemini-system and --gemini-system-defaults are mutually exclusive");
        }

        Ok(())
    }

    fn validate_global_constraints(self, effective_global: bool) -> Result<()> {
        if self.codex_requirements && !effective_global {
            anyhow::bail!(
                "--codex-requirements requires --global (Codex requirements are system-wide)"
            );
        }

        if self.codex_managed_config && !effective_global {
            anyhow::bail!(
                "--codex-managed-config requires --global (Codex managed_config.toml is system-wide)",
            );
        }

        if self.gemini_system && !effective_global {
            anyhow::bail!(
                "--gemini-system requires --global (Gemini system settings are system-wide)"
            );
        }

        if self.gemini_system_defaults && !effective_global {
            anyhow::bail!(
                "--gemini-system-defaults requires --global (Gemini system defaults are system-wide)"
            );
        }

        Ok(())
    }

    fn resolve_target_config(
        self,
        target_config: Option<std::path::PathBuf>,
    ) -> Option<std::path::PathBuf> {
        target_config.or_else(|| {
            if self.gemini_system {
                Some(agent_paths::gemini_cli_system_settings_path())
            } else if self.gemini_system_defaults {
                Some(agent_paths::gemini_cli_system_defaults_path())
            } else {
                None
            }
        })
    }
}

fn build_sync_options(
    args: cli::ConfigSyncArgs,
    app_config: Option<&AppConfig>,
) -> Result<SyncOptions> {
    let cli::ConfigSyncArgs {
        config,
        dry_run,
        backup,
        prune,
        target_config,
        global,
        agent,
        scope,
        codex_requirements,
        codex_managed_config,
        gemini_system,
        gemini_system_defaults,
    } = args;
    let flags = SyncFlagSet {
        scope,
        codex_requirements,
        codex_managed_config,
        gemini_system,
        gemini_system_defaults,
    };

    let effective_agent = determine_agent(agent, app_config);
    flags.validate(effective_agent)?;

    let effective_global = compute_effective_global(global, flags.scope);
    flags.validate_global_constraints(effective_global)?;
    let effective_target_config = flags.resolve_target_config(target_config);

    Ok(SyncOptions {
        config_path: config,
        target_config_path: effective_target_config,
        dry_run,
        backup,
        prune,
        global: effective_global,
        agent_override: agent,
        claude_code_scope: flags.scope,
        codex_requirements: flags.codex_requirements,
        codex_managed_config: flags.codex_managed_config,
        gemini_system: flags.gemini_system,
        gemini_system_defaults: flags.gemini_system_defaults,
    })
}

fn compute_effective_global(
    global: bool,
    scope: Option<claudius::app_config::ClaudeCodeScope>,
) -> bool {
    scope.map_or(global, |claude_scope| match claude_scope {
        claudius::app_config::ClaudeCodeScope::Managed
        | claudius::app_config::ClaudeCodeScope::User => true,
        claudius::app_config::ClaudeCodeScope::Project
        | claudius::app_config::ClaudeCodeScope::Local => false,
    })
}

fn run_config_validate(
    args: cli::ConfigValidateArgs,
    app_config: Option<&AppConfig>,
) -> Result<()> {
    let cli::ConfigValidateArgs { agent, scope, strict } = args;
    let effective_agent =
        agent.or_else(|| app_config.and_then(|cfg| cfg.default.as_ref()).map(|d| d.agent));

    if scope.is_some() && agent != Some(claudius::app_config::Agent::ClaudeCode) {
        anyhow::bail!("--scope is only supported with --agent claude-code");
    }

    let config_dir =
        Config::get_config_dir().context("Failed to determine Claudius config directory")?;
    let diagnostics = collect_config_diagnostics(&config_dir, effective_agent, scope, app_config)?;

    if diagnostics.is_empty() {
        println!("Configuration validation passed");
        return Ok(());
    }

    println!("Configuration diagnostics ({}):", diagnostics.len());
    for diagnostic in &diagnostics {
        println!("  - {diagnostic}");
    }

    if strict
        && diagnostics.iter().any(|diagnostic| {
            diagnostic.severity >= claudius::validation::DiagnosticSeverity::Warning
        })
    {
        anyhow::bail!("Validation failed due to warnings or errors (--strict)");
    }

    Ok(())
}

fn run_config_migrate(args: cli::ConfigMigrateArgs, _app_config: Option<&AppConfig>) -> Result<()> {
    let cli::ConfigMigrateArgs { agent, dry_run } = args;

    let config_dir =
        Config::get_config_dir().context("Failed to determine Claudius config directory")?;
    let plan = claudius::config_migrate::plan_migration(&config_dir, agent)?;

    for note in &plan.notes {
        println!("Note: {note}");
    }

    if plan.files.is_empty() {
        println!("No deprecated settings found; nothing to migrate");
        return Ok(());
    }

    for file in &plan.files {
        print_file_migration(file, dry_run);
    }

    if dry_run {
        println!("Dry run: no files were modified");
        return Ok(());
    }

    let backups = claudius::config_migrate::apply_migration(&plan)?;
    for backup in &backups {
        println!("Backup created: {backup}");
    }
    println!("Migration complete: {} file(s) updated", plan.files.len());
    Ok(())
}

fn print_file_migration(file: &claudius::config_migrate::FileMigration, dry_run: bool) {
    println!("{}:", file.path.display());
    for change in &file.changes {
        println!("  - {change}");
    }
    if dry_run {
        let diff = similar::TextDiff::from_lines(&file.original, &file.migrated);
        print!("{}", diff.unified_diff().context_radius(2).header("current", "migrated"));
    }
}

fn collect_config_diagnostics(
    config_dir: &std::path::Path,
    effective_agent: Option<claudius::app_config::Agent>,
    claude_scope: Option<claudius::app_config::ClaudeCodeScope>,
    app_config: Option<&AppConfig>,
) -> Result<Vec<claudius::validation::Diagnostic>> {
    let mut diagnostics = app_config
        .map_or_default(|config| claudius::validation::validate_app_config(config).diagnostics);

    diagnostics.extend(
        validate_mcp_server_sources(config_dir)?
            .into_iter()
            .map(claudius::validation::Diagnostic::warning),
    );
    diagnostics.extend(validate_agent_sources(config_dir, effective_agent, claude_scope)?);
    diagnostics.extend(
        skills::validate_claudius_skill_sources(config_dir, effective_agent)?
            .warnings
            .into_iter()
            .map(claudius::validation::Diagnostic::warning),
    );

    Ok(diagnostics)
}

fn validate_mcp_server_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mcp_servers_path = config_dir.join("mcpServers.json");
    let mcp_servers = reader::read_mcp_servers_config(&mcp_servers_path).with_context(|| {
        format!("Failed to read MCP servers config: {}", mcp_servers_path.display())
    })?;

    Ok(mcp_servers
        .mcp_servers
        .iter()
        .filter(|(_, server)| server.command.is_none() && server.url.is_none())
        .map(|(name, _)| {
            format!(
                "{}: mcpServers.{name} must define either command or url",
                mcp_servers_path.display(),
            )
        })
        .collect())
}

fn validate_agent_sources(
    config_dir: &std::path::Path,
    effective_agent: Option<claudius::app_config::Agent>,
    claude_scope: Option<claudius::app_config::ClaudeCodeScope>,
) -> Result<Vec<claudius::validation::Diagnostic>> {
    use claudius::app_config::Agent;

    match effective_agent {
        Some(Agent::Claude) => validate_claude_settings_sources(config_dir, None),
        Some(Agent::ClaudeCode) => validate_claude_code_sources(config_dir, claude_scope),
        Some(Agent::Codex) => validate_codex_sources(config_dir).map(warning_diagnostics),
        Some(Agent::Gemini) => validate_gemini_sources(config_dir).map(warning_diagnostics),
        Some(Agent::OpenCode) => {
            validate_opencode_sources(config_dir, true).map(warning_diagnostics)
        },
        Some(Agent::Antigravity) => {
            validate_antigravity_sources(config_dir, true).map(warning_diagnostics)
        },
        None => {
            let mut diagnostics = validate_claude_code_sources(config_dir, None)?;
            diagnostics.extend(warning_diagnostics(validate_codex_sources(config_dir)?));
            diagnostics.extend(warning_diagnostics(validate_gemini_sources(config_dir)?));
            diagnostics.extend(warning_diagnostics(validate_opencode_sources(config_dir, false)?));
            diagnostics
                .extend(warning_diagnostics(validate_antigravity_sources(config_dir, false)?));
            Ok(diagnostics)
        },
    }
}

fn warning_diagnostics(warnings: Vec<String>) -> Vec<claudius::validation::Diagnostic> {
    warnings.into_iter().map(claudius::validation::Diagnostic::warning).collect()
}

fn run_config_doctor(args: cli::ConfigDoctorArgs) -> Result<()> {
    let report = run_doctor(DoctorOptions { global: args.global, agent_filter: args.agent })?;
    println!("{}", render_report(&report));
    Ok(())
}

fn validate_claude_code_sources(
    config_dir: &std::path::Path,
    scope: Option<claudius::app_config::ClaudeCodeScope>,
) -> Result<Vec<claudius::validation::Diagnostic>> {
    let mut diagnostics = validate_claude_settings_sources(config_dir, scope)?;
    diagnostics.extend(warning_diagnostics(validate_claude_code_subagent_sources(config_dir)?));
    Ok(diagnostics)
}

fn validate_claude_settings_sources(
    config_dir: &std::path::Path,
    scope: Option<claudius::app_config::ClaudeCodeScope>,
) -> Result<Vec<claudius::validation::Diagnostic>> {
    let claude_settings_path = config_dir.join("claude.settings.json");
    let legacy_settings_path = config_dir.join("settings.json");

    let settings_candidate = if claude_settings_path.exists() {
        Some(claude_settings_path)
    } else if legacy_settings_path.exists() {
        Some(legacy_settings_path)
    } else {
        None
    };

    let Some(settings_path) = settings_candidate else {
        return Ok(Vec::new());
    };

    let content = std::fs::read_to_string(&settings_path)
        .with_context(|| format!("Failed to read {}", settings_path.display()))?;
    let json_value: serde_json::Value = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse JSON from {}", settings_path.display()))?;

    let mut diagnostics = claudius::validation::validate_claude_settings(&json_value)
        .into_iter()
        .map(|warning| claudius::validation::Diagnostic::warning(warning).with_path(&settings_path))
        .collect::<Vec<_>>();

    if let Some(claude_scope) = scope {
        diagnostics.extend(
            claudius::claude_settings::validate_claude_settings_scope(&json_value, claude_scope)
                .into_iter()
                .map(|diagnostic| diagnostic.with_path(&settings_path)),
        );
    }

    // Ensure Settings struct deserialization succeeds (we preserve unknown fields via `extra`).
    let _: claudius::config::Settings = serde_json::from_value(json_value).with_context(|| {
        format!("Failed to deserialize Settings from {}", settings_path.display())
    })?;

    // Legacy settings.json is not agent-specific, so annotate which file was used.
    if settings_path.file_name().and_then(|n| n.to_str()) == Some("settings.json") {
        diagnostics.push(
            claudius::validation::Diagnostic::info(
                "Using legacy settings.json (consider migrating to claude.settings.json)",
            )
            .with_path(&settings_path),
        );
    }

    Ok(diagnostics)
}

fn validate_codex_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();

    let codex_settings_path = config_dir.join("codex.settings.toml");
    if codex_settings_path.exists() {
        warnings.extend(validate_codex_settings_like_file(&codex_settings_path)?);
    }

    let codex_requirements_path = config_dir.join("codex.requirements.toml");
    if codex_requirements_path.exists() {
        warnings.extend(validate_codex_requirements_file(&codex_requirements_path)?);
    }

    if let Some((managed_config_path, is_legacy)) = select_codex_managed_config_source(config_dir) {
        warnings.extend(validate_codex_settings_like_file(&managed_config_path)?);

        if is_legacy {
            warnings.push(format!(
                "{}: Using legacy managed_config.toml (consider migrating to codex.managed_config.toml)",
                managed_config_path.display(),
            ));
        }
    }

    Ok(warnings)
}

fn validate_codex_requirements_file(path: &std::path::Path) -> Result<Vec<String>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&content).with_context(|| format!("Failed to parse {}", path.display()))?;

    Ok(claudius::codex_settings::validate_codex_requirements(&value)
        .into_iter()
        .map(|warning| format!("{}: {warning}", path.display()))
        .collect())
}

fn validate_codex_settings_like_file(path: &std::path::Path) -> Result<Vec<String>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&content).with_context(|| format!("Failed to parse {}", path.display()))?;

    let warnings = claudius::codex_settings::validate_codex_settings(&value)
        .into_iter()
        .map(|w| format!("{}: {w}", path.display()))
        .collect::<Vec<_>>();

    let _: claudius::codex_settings::CodexSettings = toml::from_str(&content)
        .with_context(|| format!("Failed to deserialize {}", path.display()))?;

    Ok(warnings)
}

fn select_codex_managed_config_source(
    config_dir: &std::path::Path,
) -> Option<(std::path::PathBuf, bool)> {
    let codex_managed_config_path = config_dir.join("codex.managed_config.toml");
    if codex_managed_config_path.exists() {
        return Some((codex_managed_config_path, false));
    }

    let legacy_managed_config_path = config_dir.join("managed_config.toml");
    legacy_managed_config_path
        .exists()
        .then_some((legacy_managed_config_path, true))
}

/// Validate `OpenCode` sources. When `explicit` is false (validating every
/// agent), shared MCP servers are only checked against the `OpenCode` schema if
/// an `OpenCode` settings source exists, to avoid noise for non-users.
fn validate_opencode_sources(config_dir: &std::path::Path, explicit: bool) -> Result<Vec<String>> {
    use claudius::opencode_settings;

    let settings_path = config_dir.join(opencode_settings::OPENCODE_SETTINGS_SOURCE_FILE);
    let settings = opencode_settings::read_opencode_settings(&settings_path)?;
    if settings.is_none() && !explicit {
        return Ok(Vec::new());
    }

    let mut warnings: Vec<String> = settings
        .map_or_default(|map| {
            opencode_settings::validate_opencode_settings(&serde_json::Value::Object(map))
        })
        .into_iter()
        .map(|warning| format!("{}: {warning}", settings_path.display()))
        .collect();

    let mcp_servers_path = config_dir.join("mcpServers.json");
    if mcp_servers_path.exists() {
        let mcp_servers =
            reader::read_mcp_servers_config(&mcp_servers_path).with_context(|| {
                format!("Failed to read MCP servers config: {}", mcp_servers_path.display())
            })?;
        warnings.extend(
            opencode_settings::validate_opencode_mcp_server_configs(&mcp_servers.mcp_servers)
                .into_iter()
                .map(|warning| format!("{}: {warning}", mcp_servers_path.display())),
        );
    }

    Ok(warnings)
}

/// Validate Antigravity sources. When `explicit` is false (validating every
/// agent), shared MCP servers are only checked against Antigravity if an
/// Antigravity settings source exists, to avoid noise for non-users.
fn validate_antigravity_sources(
    config_dir: &std::path::Path,
    explicit: bool,
) -> Result<Vec<String>> {
    use claudius::antigravity_settings;

    let settings_path = config_dir.join(antigravity_settings::ANTIGRAVITY_SETTINGS_SOURCE_FILE);
    let settings = antigravity_settings::read_json_object(&settings_path)?;
    if settings.is_none() && !explicit {
        return Ok(Vec::new());
    }

    let mut warnings: Vec<String> = settings
        .map_or_default(|map| {
            antigravity_settings::validate_antigravity_settings(&serde_json::Value::Object(map))
        })
        .into_iter()
        .map(|warning| format!("{}: {warning}", settings_path.display()))
        .collect();

    let mcp_servers_path = config_dir.join("mcpServers.json");
    if mcp_servers_path.exists() {
        let mcp_servers =
            reader::read_mcp_servers_config(&mcp_servers_path).with_context(|| {
                format!("Failed to read MCP servers config: {}", mcp_servers_path.display())
            })?;
        warnings.extend(
            antigravity_settings::validate_antigravity_mcp_server_configs(&mcp_servers.mcp_servers)
                .into_iter()
                .map(|warning| format!("{}: {warning}", mcp_servers_path.display())),
        );
    }

    Ok(warnings)
}

fn validate_gemini_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let mcp_servers_path = config_dir.join("mcpServers.json");

    if mcp_servers_path.exists() {
        let mcp_servers =
            reader::read_mcp_servers_config(&mcp_servers_path).with_context(|| {
                format!("Failed to read MCP servers config: {}", mcp_servers_path.display())
            })?;

        warnings.extend(
            claudius::gemini_settings::validate_gemini_mcp_server_configs(&mcp_servers.mcp_servers)
                .into_iter()
                .map(|warning| format!("{}: {warning}", mcp_servers_path.display())),
        );
    }

    let gemini_settings_paths =
        [config_dir.join("gemini.settings.json"), config_dir.join("gemini.system_defaults.json")];

    for gemini_settings_path in gemini_settings_paths {
        if !gemini_settings_path.exists() {
            continue;
        }

        let content = std::fs::read_to_string(&gemini_settings_path)
            .with_context(|| format!("Failed to read {}", gemini_settings_path.display()))?;
        let json_value: serde_json::Value = serde_json::from_str(&content).with_context(|| {
            format!("Failed to parse JSON from {}", gemini_settings_path.display())
        })?;

        warnings.extend(
            claudius::gemini_settings::validate_gemini_settings(&json_value)
                .into_iter()
                .map(|w| format!("{}: {w}", gemini_settings_path.display())),
        );

        let _: claudius::gemini_settings::GeminiSettings = serde_json::from_value(json_value)
            .with_context(|| format!("Failed to deserialize {}", gemini_settings_path.display()))?;
    }

    warnings.extend(validate_gemini_command_sources(config_dir)?);
    warnings.extend(validate_gemini_agent_sources(config_dir)?);

    Ok(warnings)
}

fn validate_gemini_command_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let commands_dir = config_dir.join("commands").join("gemini");
    let mut command_files = Vec::new();
    collect_files_with_extension(&commands_dir, "toml", &mut command_files)?;

    for command_file in command_files {
        let result = claudius::validation::validate_gemini_command_file(&command_file)?;
        warnings.extend(
            result
                .diagnostics
                .into_iter()
                .map(|diagnostic| format!("{}: {}", command_file.display(), diagnostic.message)),
        );
    }

    Ok(warnings)
}

fn validate_gemini_agent_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let agents_dir = config_dir.join("agents").join("gemini");
    let mut agent_files = Vec::new();
    collect_files_with_extension(&agents_dir, "md", &mut agent_files)?;

    for agent_file in agent_files {
        let result = claudius::validation::validate_gemini_agent_file(&agent_file)?;
        warnings.extend(
            result
                .diagnostics
                .into_iter()
                .map(|diagnostic| format!("{}: {}", agent_file.display(), diagnostic.message)),
        );
    }

    Ok(warnings)
}

fn validate_claude_code_subagent_sources(config_dir: &std::path::Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let agents_dir = config_dir.join("agents").join("claude-code");
    let mut agent_files = Vec::new();
    collect_files_with_extension(&agents_dir, "md", &mut agent_files)?;

    for agent_file in agent_files {
        let result = claudius::validation::validate_claude_code_subagent_file(&agent_file)?;
        warnings.extend(
            result
                .diagnostics
                .into_iter()
                .map(|diagnostic| format!("{}: {}", agent_file.display(), diagnostic.message)),
        );
    }

    Ok(warnings)
}

fn collect_files_with_extension(
    dir: &std::path::Path,
    extension: &str,
    files: &mut Vec<std::path::PathBuf>,
) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }

    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("Failed to read directory: {}", dir.display()))?
    {
        let path = entry?.path();
        if path.is_dir() {
            collect_files_with_extension(&path, extension, files)?;
            continue;
        }

        if path.extension().and_then(|value| value.to_str()) == Some(extension) {
            files.push(path);
        }
    }

    Ok(())
}

fn run_list_context(args: cli::ContextListArgs, _app_config: Option<&AppConfig>) -> Result<()> {
    let rules_dir = ensure_rules_directory()?;
    let mut rules = Vec::new();
    collect_md_files(&rules_dir, &rules_dir, &mut rules)?;
    rules.sort();

    if rules.is_empty() {
        println!("No rules found in {}", rules_dir.display());
        return Ok(());
    }

    println!("Rules directory: {}", rules_dir.display());

    if args.tree {
        let mut tree = RulesTree::default();
        for rule in &rules {
            let components: Vec<&str> =
                rule.split('/').filter(|segment| !segment.is_empty()).collect();
            if components.is_empty() {
                continue;
            }
            insert_rule_path(&mut tree, &components);
        }
        print_rules_tree(&tree, "");
    } else {
        println!("Available rules ({}):", rules.len());
        for rule in &rules {
            println!("  - {rule}");
        }
    }

    Ok(())
}

#[derive(Default)]
struct RulesTree {
    directories: BTreeMap<String, Self>,
    files: BTreeSet<String>,
}

fn insert_rule_path(node: &mut RulesTree, components: &[&str]) {
    if let Some((head, tail)) = components.split_first() {
        if tail.is_empty() {
            node.files.insert(format!("{head}.md"));
        } else {
            insert_rule_path(node.directories.entry((*head).to_owned()).or_default(), tail);
        }
    }
}

fn print_rules_tree(node: &RulesTree, prefix: &str) {
    let total = node.directories.len().saturating_add(node.files.len());
    if total == 0 {
        return;
    }

    let mut index = 0_usize;

    for (dir, child) in &node.directories {
        index = index.saturating_add(1);
        let is_last = index == total;
        let connector = if is_last { "└── " } else { "├── " };
        println!("{prefix}{connector}{dir}/");
        let next_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
        print_rules_tree(child, &next_prefix);
    }

    for file in &node.files {
        index = index.saturating_add(1);
        let is_last = index == total;
        let connector = if is_last { "└── " } else { "├── " };
        println!("{prefix}{connector}{file}");
    }
}

/// Determine the context filename based on agent and configuration
fn determine_context_filename(
    agent_override: Option<claudius::app_config::Agent>,
    app_config: Option<&AppConfig>,
    agent: claudius::app_config::Agent,
) -> String {
    // If agent was explicitly overridden, always use agent-specific file
    if agent_override.is_some() {
        debug!("Agent explicitly overridden, using agent-specific file");
        return get_agent_context_filename(agent);
    }

    // Check for custom context file in configuration
    if let Some(config) = app_config {
        debug!("App config found: {:?}", config);
        if let Some(ref default_config) = config.default {
            debug!("Default config found: {:?}", default_config);
            if let Some(ref context_file) = default_config.context_file {
                debug!("Using custom context file from config: {}", context_file);
                return context_file.clone();
            }
        }
    }

    // Fall back to agent-based default
    debug!("Using agent default context file");
    get_agent_context_filename(agent)
}

/// Determine the target directory for context files
fn determine_target_directory(
    global: bool,
    path: Option<std::path::PathBuf>,
) -> Result<std::path::PathBuf> {
    if global {
        Ok(directories::BaseDirs::new()
            .ok_or_else(|| anyhow::anyhow!("Could not determine home directory"))?
            .home_dir()
            .to_path_buf())
    } else if let Some(p) = path {
        Ok(if p.is_absolute() { p } else { std::env::current_dir()?.join(p) })
    } else {
        std::env::current_dir().map_err(Into::into)
    }
}

fn run_append_context(
    rule: Option<String>,
    path: Option<std::path::PathBuf>,
    template_path: Option<std::path::PathBuf>,
    global: bool,
    agent_override: Option<claudius::app_config::Agent>,
    app_config: Option<&AppConfig>,
) -> Result<()> {
    // Determine agent
    let agent = agent_override
        .or_else(|| app_config.as_ref().and_then(|c| c.default.as_ref()).map(|d| d.agent))
        .unwrap_or(claudius::app_config::Agent::Claude);

    debug!("Using agent: {:?}", agent);

    // Determine context filename
    let context_filename = determine_context_filename(agent_override, app_config, agent);

    // Determine target directory
    let target_dir = determine_target_directory(global, path)?;

    let context_file_path = target_dir.join(&context_filename);
    debug!("Target context file: {}", context_file_path.display());

    if let Some(tmpl_path) = template_path {
        // Handle custom template
        append_template_to_context_file(Some(&tmpl_path), &context_file_path)?;
        println!("Template appended successfully to {context_filename}");
        Ok(())
    } else if let Some(rule_name) = rule {
        // Handle single rule
        append_rules_to_context_file(&[rule_name], &context_file_path)?;
        println!("Rule appended successfully to {context_filename}");
        Ok(())
    } else {
        // This should not happen due to CLI validation
        Err(anyhow::anyhow!("No rule or template specified"))
    }
}

fn get_agent_context_filename(agent: claudius::app_config::Agent) -> String {
    match agent {
        claudius::app_config::Agent::Claude | claudius::app_config::Agent::ClaudeCode => {
            "CLAUDE.md".to_string()
        },
        claudius::app_config::Agent::Gemini => "GEMINI.md".to_string(),
        claudius::app_config::Agent::Codex
        | claudius::app_config::Agent::OpenCode
        | claudius::app_config::Agent::Antigravity => "AGENTS.md".to_string(),
    }
}

/// Configuration for sync operation
struct SyncOptions {
    config_path: Option<std::path::PathBuf>,
    target_config_path: Option<std::path::PathBuf>,
    dry_run: bool,
    backup: bool,
    prune: bool,
    global: bool,
    agent_override: Option<claudius::app_config::Agent>,
    claude_code_scope: Option<claudius::app_config::ClaudeCodeScope>,
    codex_requirements: bool,
    codex_managed_config: bool,
    gemini_system: bool,
    gemini_system_defaults: bool,
}

fn run_sync(options: &SyncOptions, app_config: Option<&AppConfig>) -> Result<()> {
    // If global mode, no agent specified, and no custom paths provided, sync all available agents
    if options.global
        && options.agent_override.is_none()
        && options.config_path.is_none()
        && options.target_config_path.is_none()
        && options.claude_code_scope.is_none()
        && !options.codex_requirements
        && !options.codex_managed_config
        && !options.gemini_system
        && !options.gemini_system_defaults
        && app_config.is_none_or(|cfg| cfg.default.is_none())
    {
        sync_all_available_agents(options, app_config)
    } else {
        // Single agent sync (current behavior)
        let (agent_context, config, paths) = setup_sync_context(
            SyncContextRequest {
                agent_override: options.agent_override,
                global: options.global,
                config_path: options.config_path.clone(),
                target_config_path: options.target_config_path.clone(),
                claude_code_scope: options.claude_code_scope,
                gemini_system_defaults: options.gemini_system_defaults,
            },
            app_config,
        )?;

        // Log configuration paths
        log_sync_paths(&paths, options.global, &config);

        // Execute sync operation
        let flags = SyncExecutionFlags {
            backup: options.backup,
            dry_run: options.dry_run,
            prune: options.prune,
            codex_global: CodexGlobalSyncOptions {
                requirements: options.codex_requirements,
                managed_config: options.codex_managed_config,
            },
            sync_supporting_assets: !options.gemini_system && !options.gemini_system_defaults,
        };

        execute_sync_operation(&config, &paths, agent_context, flags)
    }
}

/// Sync all available agents in global mode
fn sync_all_available_agents(options: &SyncOptions, app_config: Option<&AppConfig>) -> Result<()> {
    // Detect available agents
    let available_agents = Config::detect_available_agents()?;

    if available_agents.is_empty() {
        warn!("No agent configuration files found in config directory");
        // Still sync skills if they exist
        let config = Config::new_with_agent(true, None)?;
        let _ = sync_supporting_assets(
            &config,
            AgentContext::new(None, None),
            SyncBehavior { dry_run: options.dry_run, prune: options.prune },
        );
        return Ok(());
    }

    println!(
        "Found configurations for {} agent(s): {}",
        available_agents.len(),
        available_agents.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>().join(", ")
    );

    // Sync each available agent
    for agent in &available_agents {
        let agent_name = match agent {
            claudius::app_config::Agent::Claude => "Claude",
            claudius::app_config::Agent::ClaudeCode => "Claude Code",
            claudius::app_config::Agent::Codex => "Codex",
            claudius::app_config::Agent::Gemini => "Gemini",
            claudius::app_config::Agent::OpenCode => "OpenCode",
            claudius::app_config::Agent::Antigravity => "Antigravity",
        };
        println!("\nSyncing agent: {agent_name}");
        println!("===============================================");

        let (agent_context, config, paths) = setup_sync_context(
            SyncContextRequest {
                agent_override: Some(*agent),
                global: true,
                config_path: options.config_path.clone(),
                target_config_path: options.target_config_path.clone(),
                claude_code_scope: None,
                gemini_system_defaults: false,
            },
            app_config,
        )?;

        // Log configuration paths
        log_sync_paths(&paths, true, &config);

        // Execute sync operation for this agent
        let flags = SyncExecutionFlags {
            backup: options.backup,
            dry_run: options.dry_run,
            prune: options.prune,
            codex_global: CodexGlobalSyncOptions::default(),
            sync_supporting_assets: true,
        };

        execute_sync_operation(&config, &paths, agent_context, flags)?;
    }

    println!("\nAll agent configurations synced successfully");
    Ok(())
}

/// Setup sync context with agent and paths
fn setup_sync_context(
    request: SyncContextRequest,
    app_config: Option<&AppConfig>,
) -> Result<(AgentContext, Config, SyncPaths)> {
    let agent = determine_agent(request.agent_override, app_config);
    if let Some(a) = agent {
        debug!("Using agent: {:?}", a);
    }

    if request.claude_code_scope.is_some() && agent != Some(claudius::app_config::Agent::ClaudeCode)
    {
        anyhow::bail!("--scope is only supported with --agent claude-code");
    }

    let agent_context = AgentContext::new(agent, request.claude_code_scope);
    if agent_context.is_gemini {
        warn!(
            "--agent gemini is deprecated: Gemini CLI was retired for consumer accounts on 2026-06-18; migrate to --agent antigravity"
        );
    }
    let mut config = Config::new_with_agent(request.global, agent)?;

    if request.gemini_system_defaults && agent_context.is_gemini {
        let config_dir =
            Config::get_config_dir().context("Failed to determine Claudius config directory")?;
        config.settings_path = config_dir.join("gemini.system_defaults.json");
    }

    let default_target_config = match agent_context.claude_code_scope {
        Some(claudius::app_config::ClaudeCodeScope::Managed)
            if agent_context.is_claude_code && request.global =>
        {
            agent_paths::claude_code_managed_mcp_path()
        },
        Some(claudius::app_config::ClaudeCodeScope::Local)
            if agent_context.is_claude_code && !request.global =>
        {
            let base_dirs = directories::BaseDirs::new()
                .ok_or_else(|| anyhow::anyhow!("Could not determine home directory"))?;
            base_dirs.home_dir().join(".claude.json")
        },
        _ => config.target_config_path.clone(),
    };

    let paths = SyncPaths {
        mcp_servers: request.config_path.unwrap_or_else(|| config.mcp_servers_path.clone()),
        target_config: request.target_config_path.unwrap_or(default_target_config),
    };

    Ok((agent_context, config, paths))
}

/// Container for sync paths
struct SyncPaths {
    mcp_servers: std::path::PathBuf,
    target_config: std::path::PathBuf,
}

/// Log sync configuration paths
fn log_sync_paths(paths: &SyncPaths, global: bool, config: &Config) {
    debug!("MCP servers config: {}", paths.mcp_servers.display());
    debug!(
        "Target config: {} ({}):",
        paths.target_config.display(),
        if global { "global" } else { "project-local" }
    );
    debug!("Settings file: {}", config.settings_path.display());
}

#[derive(Clone, Copy, Debug)]
struct SyncExecutionFlags {
    backup: bool,
    dry_run: bool,
    prune: bool,
    codex_global: CodexGlobalSyncOptions,
    sync_supporting_assets: bool,
}

#[derive(Debug, Clone)]
struct SyncContextRequest {
    agent_override: Option<claudius::app_config::Agent>,
    global: bool,
    config_path: Option<std::path::PathBuf>,
    target_config_path: Option<std::path::PathBuf>,
    claude_code_scope: Option<claudius::app_config::ClaudeCodeScope>,
    gemini_system_defaults: bool,
}

/// Execute the main sync operation
fn execute_sync_operation(
    config: &Config,
    paths: &SyncPaths,
    agent_context: AgentContext,
    flags: SyncExecutionFlags,
) -> Result<()> {
    let read_result = read_configurations(config, &paths.mcp_servers, agent_context)?;
    let mut claude_config = load_target_claude_config(config, &paths.target_config, agent_context)?;
    if flags.backup {
        handle_backup(
            config,
            &paths.target_config,
            &read_result,
            agent_context,
            flags.codex_global,
        )?;
    }
    merge_all_configs(&mut claude_config, &read_result, agent_context, config.is_global)?;

    finalize_sync_operation(config, paths, agent_context, flags, &claude_config, &read_result)
}

fn load_target_claude_config(
    config: &Config,
    target_config: &std::path::Path,
    agent_context: AgentContext,
) -> Result<claudius::config::ClaudeConfig> {
    debug!("Reading target configuration");

    // Antigravity re-reads its mcp_config.json at write time so that servers it
    // manages itself (for example via `agy mcp add`) are preserved untouched.
    if (config.is_global && agent_context.is_codex) || agent_context.is_antigravity {
        return Ok(claudius::config::ClaudeConfig { mcp_servers: None, other: HashMap::new() });
    }

    reader::read_claude_config(target_config).context("Failed to read target configuration")
}

fn finalize_sync_operation(
    config: &Config,
    paths: &SyncPaths,
    agent_context: AgentContext,
    flags: SyncExecutionFlags,
    claude_config: &claudius::config::ClaudeConfig,
    read_result: &ReadConfigResult,
) -> Result<()> {
    if flags.dry_run {
        return run_sync_dry_run(config, paths, agent_context, flags, claude_config, read_result);
    }

    write_configurations(
        config,
        claude_config,
        &paths.target_config,
        read_result,
        agent_context,
        flags.codex_global,
    )?;
    sync_supporting_assets_if_enabled(config, agent_context, flags, false);

    Ok(())
}

fn run_sync_dry_run(
    config: &Config,
    paths: &SyncPaths,
    agent_context: AgentContext,
    flags: SyncExecutionFlags,
    claude_config: &claudius::config::ClaudeConfig,
    read_result: &ReadConfigResult,
) -> Result<()> {
    let supporting_assets = collect_supporting_assets_report(config, agent_context, flags, true);

    handle_dry_run(
        config,
        &paths.target_config,
        claude_config,
        read_result,
        agent_context,
        flags.codex_global,
    )?;

    if let Some(report) = supporting_assets {
        print_supporting_assets_dry_run(&report);
    }

    Ok(())
}

fn collect_supporting_assets_report(
    config: &Config,
    agent_context: AgentContext,
    flags: SyncExecutionFlags,
    dry_run: bool,
) -> Option<SupportingAssetSyncReport> {
    flags.sync_supporting_assets.then(|| {
        sync_supporting_assets(config, agent_context, SyncBehavior { dry_run, prune: flags.prune })
    })
}

fn sync_supporting_assets_if_enabled(
    config: &Config,
    agent_context: AgentContext,
    flags: SyncExecutionFlags,
    dry_run: bool,
) {
    let _ = collect_supporting_assets_report(config, agent_context, flags, dry_run);
}

fn print_skill_sync_result(reports: &[skills::SkillSyncReport], dry_run: bool) {
    if reports.iter().all(skills::SkillSyncReport::is_empty) {
        println!("No skills to sync");
        return;
    }

    if dry_run {
        print_skill_sync_dry_run(reports);
        return;
    }

    print_skill_sync_summary(reports);
}

fn print_skill_sync_dry_run(reports: &[skills::SkillSyncReport]) {
    println!("Dry run mode - not writing changes");
    for report in reports {
        if report.is_empty() {
            continue;
        }

        println!("\n--- Skills ({}) ---", report.target_dir.display());
        if !report.synced_skills.is_empty() {
            println!("Would sync {} skill(s):", report.synced_skills.len());
            for skill in &report.synced_skills {
                println!("  + {skill}");
            }
        }
        if !report.pruned_files.is_empty() {
            println!("Would prune {} stale file(s):", report.pruned_files.len());
            for path in &report.pruned_files {
                println!("  - {path}");
            }
        }
    }
}

fn print_skill_sync_summary(reports: &[skills::SkillSyncReport]) {
    let synced_skills =
        reports.first().map_or_else(Vec::new, |report| report.synced_skills.clone());
    if !synced_skills.is_empty() {
        println!("Successfully synced {} skill(s):", synced_skills.len());
        for skill in &synced_skills {
            println!("  - {skill}");
        }
    }

    for report in reports.iter().filter(|report| !report.pruned_files.is_empty()) {
        println!(
            "Pruned {} stale skill file(s) from {}:",
            report.pruned_files.len(),
            report.target_dir.display()
        );
        for path in &report.pruned_files {
            println!("  - {path}");
        }
    }

    if reports.len() > 1 {
        println!("Published to:");
        for report in reports {
            println!("  - {}", report.target_dir.display());
        }
    }
}

/// Execute command with inherited stdio
fn execute_command(program: &str, args: &[String]) -> Result<std::process::ExitStatus> {
    use std::process::{Command, Stdio};

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| format!("Failed to execute command: {program}"))?;

    child.wait().with_context(|| format!("Failed to wait for command: {program}"))
}

/// Handle the exit status of a child process
fn handle_exit_status(status: std::process::ExitStatus) -> ! {
    if !status.success() {
        if let Some(code) = status.code() {
            debug!("Command exited with code: {}", code);
            std::process::exit(code);
        }
        // Terminated by signal (Unix)
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(signal) = status.signal() {
                error!("Command terminated by signal: {}", signal);
                // Exit with 128 + signal number (standard Unix convention)
                std::process::exit(128_i32.saturating_add(signal));
            }
        }
        error!("Command terminated abnormally");
        std::process::exit(1);
    }
    std::process::exit(0);
}

fn run_command(command: &[String], app_config: Option<&AppConfig>) -> Result<()> {
    if command.is_empty() {
        error!("No command specified");
        std::process::exit(1);
    }

    if let Err(error) = resolve_and_inject_secrets(app_config) {
        error!("Failed to resolve secrets: {}", error);
        std::process::exit(1);
    }

    // Check if profiling is enabled
    #[allow(unused_variables)]
    let profiling_enabled = std::env::var("CLAUDIUS_PROFILE").is_ok();

    #[cfg(feature = "profiling")]
    let status = if profiling_enabled {
        profile_report("run-command", || run_command_inner(command))??
    } else {
        run_command_inner(command)?
    };

    #[cfg(not(feature = "profiling"))]
    let status = {
        let _ = profiling_enabled; // Suppress unused variable warning
        run_command_inner(command)?
    };

    handle_exit_status(status);
}

fn run_command_inner(command: &[String]) -> Result<std::process::ExitStatus> {
    // Secrets are already resolved in run_command(), no need to resolve again

    // Extract command and arguments
    let (program, args) =
        command.split_first().ok_or_else(|| anyhow::anyhow!("Command is empty"))?;

    debug!("Running command: {}", command.join(" "));

    // Execute command and handle exit status
    execute_command(program, args)
}

// Helper functions for run_install_context
fn collect_md_files(
    dir: &std::path::Path,
    base_dir: &std::path::Path,
    rules: &mut Vec<String>,
) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Recurse into subdirectories
            collect_md_files(&path, base_dir, rules)?;
        } else {
            process_file_entry(&path, base_dir, rules);
        }
    }
    Ok(())
}

fn process_file_entry(path: &std::path::Path, base_dir: &std::path::Path, rules: &mut Vec<String>) {
    let Some(filename) = path.file_name().and_then(|f| f.to_str()) else { return };
    if !filename.to_ascii_lowercase().ends_with(".md") {
        return;
    }

    // Get relative path from base_dir without .md extension
    let Ok(relative_path) = path.strip_prefix(base_dir) else { return };
    let Some(rule_path) = relative_path.to_str() else { return };

    // Remove .md extension and use forward slashes
    let rule_name = rule_path.trim_end_matches(".md").replace('\\', "/");
    rules.push(rule_name);
}

fn copy_rules(
    rules_to_copy: &[String],
    source_rules_dir: &std::path::Path,
    rules_dir: &std::path::Path,
) -> Result<Vec<String>> {
    use std::fs;

    let mut copied_rules = Vec::new();
    for rule_name in rules_to_copy {
        let source_path = source_rules_dir.join(format!("{rule_name}.md"));
        let dest_path = rules_dir.join(format!("{rule_name}.md"));

        debug!("Checking for rule at: {}", source_path.display());

        if !source_path.exists() {
            warn!("Rule '{}' not found at {}", rule_name, source_path.display());
            continue;
        }

        // Create subdirectories if needed
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create directory: {}", parent.display()))?;
        }

        fs::copy(&source_path, &dest_path).with_context(|| {
            format!("Failed to copy {} to {}", source_path.display(), dest_path.display())
        })?;

        copied_rules.push(rule_name.clone());
        println!("Installed rule: {rule_name}");
    }

    if copied_rules.is_empty() {
        error!("No rules were installed");
        return Err(anyhow::anyhow!("No valid rules found"));
    }

    Ok(copied_rules)
}

const CLAUDIUS_RULES_SECTION_START: &str = "<!-- CLAUDIUS_RULES_START -->";
const CLAUDIUS_RULES_SECTION_END: &str = "<!-- CLAUDIUS_RULES_END -->";

fn add_reference_directive(
    target_dir: &std::path::Path,
    rules_dir: &std::path::Path,
    context_filename: &str,
    copied_rules: &[String],
) -> Result<()> {
    use std::fs;
    use std::io::Write;

    let context_file_path = target_dir.join(context_filename);

    // Calculate relative path from target_dir to rules_dir
    let relative_rules_path = rules_dir
        .strip_prefix(target_dir)
        .map_or_else(|_| rules_dir.to_path_buf(), std::path::Path::to_path_buf);

    // Read existing content
    let existing_content = if context_file_path.exists() {
        fs::read_to_string(&context_file_path)?
    } else {
        String::new()
    };

    let reference_directive = build_reference_directive(&relative_rules_path, copied_rules)?;

    if existing_content.contains(CLAUDIUS_RULES_SECTION_START) {
        let new_content = replace_existing_reference_section(
            &existing_content,
            &reference_directive,
            context_filename,
        )?;

        fs::write(&context_file_path, new_content)
            .with_context(|| format!("Failed to update {}", context_file_path.display()))?;
        println!("Updated managed rule reference section in {context_filename}");
        return Ok(());
    }

    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&context_file_path)
        .with_context(|| format!("Failed to open {}", context_file_path.display()))?;

    file.write_all(reference_directive.as_bytes())?;
    println!("Added managed rule reference section to {context_filename}");
    Ok(())
}

fn build_reference_directive(
    relative_rules_path: &std::path::Path,
    copied_rules: &[String],
) -> Result<String> {
    let rule_list = build_installed_rules_list(relative_rules_path, copied_rules)?;

    Ok(format!(
        "\n{section_start}\n\
# External Rule References\n\
\n\
The following rules from `{rules_dir}` are installed:\n\
\n\
{rule_list}\
\n\
Read these files to understand the project conventions and guidelines.\n\
{section_end}\n",
        section_start = CLAUDIUS_RULES_SECTION_START,
        section_end = CLAUDIUS_RULES_SECTION_END,
        rules_dir = relative_rules_path.display(),
        rule_list = rule_list,
    ))
}

fn build_installed_rules_list(
    relative_rules_path: &std::path::Path,
    copied_rules: &[String],
) -> Result<String> {
    use std::fmt::Write as _;

    let mut rule_list = String::new();
    for rule_name in copied_rules {
        let rule_path = relative_rules_path.join(format!("{rule_name}.md"));
        let rule_path_str = rule_path.to_string_lossy().replace('\\', "/");
        writeln!(&mut rule_list, "- `{rule_path_str}`: {}", rule_name.replace('/', " / "))
            .map_err(|e| anyhow::anyhow!("Failed to format rules list: {e}"))?;
    }

    Ok(rule_list)
}

fn replace_existing_reference_section(
    existing_content: &str,
    reference_directive: &str,
    context_filename: &str,
) -> Result<String> {
    let Some(start_pos) = existing_content.find(CLAUDIUS_RULES_SECTION_START) else {
        return Ok(existing_content.to_string());
    };

    let remaining = existing_content
        .get(start_pos..)
        .ok_or_else(|| anyhow::anyhow!("Invalid section start boundary in {context_filename}"))?;
    let Some(end_rel) = remaining.find(CLAUDIUS_RULES_SECTION_END) else {
        anyhow::bail!("Found section start marker but no end marker in {context_filename}");
    };

    let end_pos = start_pos
        .checked_add(end_rel)
        .ok_or_else(|| anyhow::anyhow!("Section end marker position overflow"))?;
    let end_with_marker = end_pos
        .checked_add(CLAUDIUS_RULES_SECTION_END.len())
        .ok_or_else(|| anyhow::anyhow!("Section end marker position overflow"))?;

    let prefix = existing_content
        .get(..start_pos)
        .ok_or_else(|| anyhow::anyhow!("Invalid section start boundary in {context_filename}"))?;
    let suffix = existing_content
        .get(end_with_marker..)
        .ok_or_else(|| anyhow::anyhow!("Invalid section end boundary in {context_filename}"))?;

    Ok(format!("{prefix}{}{suffix}", reference_directive.trim_start()))
}

fn run_install_context(
    rules: Vec<String>,
    all: bool,
    path: Option<std::path::PathBuf>,
    agent_override: Option<claudius::app_config::Agent>,
    install_dir: Option<std::path::PathBuf>,
    app_config: Option<&AppConfig>,
) -> Result<()> {
    use std::fs;

    // Determine agent
    let agent = agent_override
        .or_else(|| app_config.as_ref().and_then(|c| c.default.as_ref()).map(|d| d.agent))
        .unwrap_or(claudius::app_config::Agent::Claude);

    debug!("Using agent: {:?}", agent);

    // Determine context filename
    let context_filename = determine_context_filename(agent_override, app_config, agent);

    // Determine target directory
    let target_dir = if let Some(p) = path {
        if p.is_absolute() {
            p
        } else {
            std::env::current_dir()?.join(p)
        }
    } else {
        std::env::current_dir()?
    };

    // Create rules directory (default: .agents/rules, or custom install_dir)
    let rules_base = install_dir.unwrap_or_else(|| std::path::PathBuf::from(".agents/rules"));
    let rules_dir = if rules_base.is_absolute() { rules_base } else { target_dir.join(rules_base) };
    fs::create_dir_all(&rules_dir)
        .with_context(|| format!("Failed to create directory: {}", rules_dir.display()))?;

    // Get config directory for source rules
    let source_rules_dir = Config::get_config_dir()?.join("rules");
    debug!("Looking for rules in: {}", source_rules_dir.display());

    // Determine which rules to copy
    let rules_to_copy = if all {
        // Get all .md files from the rules directory recursively
        println!(
            "Installing ALL rules from {} (including subdirectories)",
            source_rules_dir.display()
        );
        let mut all_rules = Vec::new();
        collect_md_files(&source_rules_dir, &source_rules_dir, &mut all_rules)?;

        if all_rules.is_empty() {
            return Err(anyhow::anyhow!("No rules found in {}", source_rules_dir.display()));
        }
        all_rules.sort(); // Sort for consistent ordering
        all_rules
    } else {
        rules
    };

    // Copy specified rules
    let copied_rules = copy_rules(&rules_to_copy, &source_rules_dir, &rules_dir)?;

    // Add the managed rule reference section to the context file.
    add_reference_directive(&target_dir, &rules_dir, &context_filename, &copied_rules)?;

    println!("Successfully installed {} rule(s) to {}", copied_rules.len(), rules_dir.display());

    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_context_sync(args: &cli::SyncContextArgs) -> Result<()> {
    let report = claudius::context_sync::sync(args).unwrap_or_else(|err| {
        eprintln!("Context sync failed: {err:#}");
        std::process::exit(2)
    });
    let preview = args.check || args.dry_run;
    for path in report.recovery {
        eprintln!("Retained displaced file at {}", path.display());
    }
    for agent in &report.agents {
        println!("{agent}: {}", if preview { "pending" } else { "updated" });
    }
    println!("{}={}", if preview { "pending" } else { "changed" }, report.agents.len());
    anyhow::ensure!(!args.check || report.agents.is_empty(), "Global context drift detected");
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn run_context_sync(_args: &cli::SyncContextArgs) -> Result<()> {
    eprintln!("Global context sync is supported only on Linux and macOS");
    std::process::exit(2)
}
