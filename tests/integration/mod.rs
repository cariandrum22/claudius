mod agent_assets_test;
mod antigravity_sync_test;
mod app_config_test;
mod cli_test;
mod codex_model_providers_test;
mod codex_sync_test;
mod codex_toml_test;
mod config_migrate_test;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod context_sync_test;
mod context_test;
mod doctor_test;
mod gemini_system_settings_test;
mod init_test;
mod install_context_test;
mod merge_interactive_test;
mod multi_agent_sync_test;
mod opencode_sync_test;
mod parallel_performance_test;
mod run_command_test;
#[cfg(unix)]
mod scripts_test;
mod secrets_fixture_test;
mod settings_test;
mod skills_test;
mod validate_test;
mod variable_expansion_test;
