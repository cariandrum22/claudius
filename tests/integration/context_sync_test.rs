#[cfg(test)]
mod tests {
    use anyhow::{ensure, Context, Result};
    use assert_cmd::Command;
    use predicates::prelude::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
        path::Path,
    };
    use tempfile::TempDir;

    fn setup() -> Result<TempDir> {
        let home = TempDir::new_in(std::env::temp_dir().canonicalize()?)?;
        let root = home.path().join(".config/claudius");
        fs::create_dir(home.path().join("workspace"))?;
        fs::create_dir_all(root.join("rules"))?;
        fs::write(root.join("global_context.toml"), "rules = ['second', 'first']\n")?;
        fs::write(root.join("rules/first.md"), "# First\n")?;
        fs::write(root.join("rules/second.md"), "# Second\n")?;
        Ok(home)
    }

    // Some sandbox filesystems reject even listing extended attributes.
    // In that case exercise the refusal path instead of expecting a write.
    macro_rules! writable_fixture {
        () => {{
            let fixture = setup()?;
            let probe = fixture.path().join(".config/claudius/global_context.toml");
            if rustix::fs::flistxattr_query(fs::File::open(probe)?)
                == Err(rustix::io::Errno::NOTSUP)
            {
                let target = fixture.path().join(".codex/AGENTS.md");
                fs::create_dir(fixture.path().join(".codex"))?;
                fs::write(&target, "unchanged")?;
                sync(fixture.path(), "codex")
                    .assert()
                    .code(2)
                    .stderr(predicate::str::contains("Cannot inspect access metadata"));
                ensure!(fs::read_to_string(target)? == "unchanged");
                return Ok(());
            }
            fixture
        }};
    }

    fn sync(home: &Path, agent: &str) -> Command {
        let mut cmd = Command::cargo_bin("claudius").expect("binary");
        cmd.current_dir(home.join("workspace"))
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("GEMINI_CLI_SYSTEM_SETTINGS_PATH", home.join("system.json"))
            .env("GEMINI_CLI_SYSTEM_DEFAULTS_PATH", home.join("defaults.json"))
            .env_remove("CODEX_HOME")
            .env_remove("OPENCODE_CONFIG_DIR")
            .env_remove("OPENCODE_CONFIG")
            .env_remove("OPENCODE_CONFIG_CONTENT")
            .env_remove("GEMINI_CLI_HOME")
            .env("CLAUDIUS_CLAUDE_CODE_MANAGED_DIR", home.join("managed-claude"))
            .env("CLAUDIUS_CODEX_REQUIREMENTS_PATH", home.join("managed-codex/requirements.toml"))
            .env(
                "CLAUDIUS_CODEX_MANAGED_CONFIG_PATH",
                home.join("managed-codex/managed_config.toml"),
            )
            .env("CLAUDIUS_CODEX_SYSTEM_CONFIG_PATH", home.join("managed-codex/config.toml"))
            .env("CLAUDIUS_OPENCODE_SYSTEM_DIR", home.join("managed-opencode"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .args(["context", "sync", "--global", "--agent", agent]);
        cmd
    }

    #[test]
    fn reject_cross_scope_paths() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        let root = home.join(".config/claudius");
        let source = overlay(home, "codex")?;
        fs::write(&source, "restricted sample")?;
        sync(home, "codex").env("CODEX_HOME", home.join(".gemini")).assert().code(2);
        fs::remove_file(root.join("rules/first.md"))?;
        symlink(source, root.join("rules/first.md"))?;
        sync(home, "claude-code").assert().code(2);
        ensure!(!home.join(".claude").exists());
        Ok(())
    }

    #[test]
    fn sync_preserves_bytes_and_is_read_only_when_clean() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let file = home.join(".codex/AGENTS.md");
        fs::create_dir(home.join(".codex"))?;
        let before = b"\xfflocal\r\n<!-- claudius:managed:start -->\r\nstale\r\n<!-- claudius:managed:end -->\r\nprivate tail";
        fs::write(&file, before)?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        sync(home, "all").arg("--check").assert().code(1);
        sync(home, "all").arg("--dry-run").assert().success();
        ensure!(!home.join(".claude").exists());
        ensure!(fs::read(&file)? == before);
        sync(home, "all").arg("--backup").assert().success();
        let after = fs::read(&file)?;
        ensure!(
            after.starts_with(b"\xfflocal\r\n<!-- claudius:managed:start -->\n# Second\n\n# First")
        );
        ensure!(after.ends_with(b"<!-- claudius:managed:end -->\r\nprivate tail"));
        let meta = fs::metadata(&file)?;
        ensure!(meta.permissions().mode() & 0o777 == 0o600);
        for path in [".claude/CLAUDE.md", ".gemini/GEMINI.md", ".config/opencode/AGENTS.md"] {
            ensure!(home.join(path).is_file());
        }
        let mut backups = fs::read_dir(home.join(".codex"))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "bak"));
        let backup = backups.next().expect("backup");
        ensure!(fs::read(&backup)? == before);
        ensure!(fs::metadata(backup)?.permissions().mode() & 0o777 == 0o600);
        sync(home, "all")
            .assert()
            .success()
            .stdout(predicate::str::contains("changed=0"));
        sync(home, "all").arg("--check").assert().success();
        ensure!(fs::metadata(file)?.modified()? == meta.modified()?);
        Ok(())
    }

    #[test]
    fn private_rules_are_scoped_and_missing_inputs_are_not_pruned() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let source = overlay(home, "codex")?;
        fs::write(&source, "private sample")?;
        let target = home.join(".codex/AGENTS.md");
        sync(home, "all")
            .assert()
            .success()
            .stdout(predicate::str::contains("private sample").not());
        ensure!(fs::read_to_string(&target)?.contains("private sample"));
        ensure!(!fs::read_to_string(home.join(".claude/CLAUDE.md"))?.contains("private sample"));
        fs::remove_file(source)?;
        sync(home, "all").assert().code(2);
        ensure!(fs::read_to_string(target)?.contains("private sample"));
        Ok(())
    }

    #[test]
    fn unsafe_last_target_prevents_any_write() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        let file = home.join(".config/opencode/AGENTS.md");
        fs::create_dir(home.join(".config/opencode"))?;
        fs::write(&file, "<!-- claudius:managed:start -->\n")?;
        sync(home, "all").assert().code(2);
        fs::remove_file(&file)?;
        symlink(home.join("absent"), &file)?;
        sync(home, "all").assert().code(2);
        ensure!(!home.join(".claude").exists());
        Ok(())
    }

    #[test]
    fn shared_discovery_avoids_duplicate_rules() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".gemini"))?;
        fs::write(home.join(".gemini/settings.json"), r#"{"context":{"fileName":["AGENTS.md"]}}"#)?;
        for scope in ["shared", "antigravity"] {
            fs::write(overlay(home, scope)?, format!("{scope} sample"))?;
        }
        sync(home, "all").assert().success();
        let shared = fs::read_to_string(home.join(".gemini/GEMINI.md"))?;
        let scoped = fs::read_to_string(home.join(".gemini/config/AGENTS.md"))?;
        ensure!(!home.join(".gemini/AGENTS.md").exists());
        ensure!(shared.contains("shared sample") && !shared.contains("antigravity sample"));
        ensure!(
            scoped.contains("antigravity sample")
                && !scoped.contains("# First")
                && !scoped.contains("shared sample")
        );
        fs::write(overlay(home, "gemini")?, "restricted sample")?;
        sync(home, "all")
            .arg("--check")
            .assert()
            .code(2)
            .stderr(predicate::str::contains("restricted sample").not());
        Ok(())
    }

    #[test]
    fn migration_rejects_duplicate_headings_and_broad_private_permissions() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let target = home.join(".codex/AGENTS.md");
        fs::create_dir(home.join(".codex"))?;
        fs::write(&target, "# First\nhandwritten")?;
        sync(home, "codex").assert().code(2);
        ensure!(fs::read_to_string(&target)? == "# First\nhandwritten");
        fs::write(&target, "handwritten")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
        sync(home, "codex").assert().success();
        ensure!(fs::read_to_string(&target)?.starts_with("handwritten\n\n<!--"));
        ensure!(fs::metadata(&target)?.permissions().mode() & 0o777 == 0o644);
        fs::write(overlay(home, "codex")?, "restricted sample")?;
        sync(home, "codex").assert().code(2);
        ensure!(!fs::read_to_string(target)?.contains("restricted sample"));
        Ok(())
    }

    fn overlay(home: &Path, scope: &str) -> Result<std::path::PathBuf> {
        let dir = home.join(".config/claudius/rules.private").join(scope);
        fs::create_dir_all(&dir)?;
        let file = dir.join("first.md");
        fs::write(&file, "scoped instruction")?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        fs::set_permissions(
            home.join(".config/claudius/rules.private"),
            fs::Permissions::from_mode(0o700),
        )?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }

    #[test]
    fn reject_public_private_sources_without_showing_contents() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let file = overlay(home, "codex")?;
        let private = home.join(".config/claudius/rules.private");
        for path in [file, private.join("codex"), private] {
            let mode = fs::metadata(&path)?.permissions();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode.mode() | 0o044))?;
            sync(home, "codex")
                .assert()
                .code(2)
                .stderr(predicate::str::contains("scoped instruction").not());
            fs::set_permissions(path, mode)?;
        }
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn reject_ambiguous_gemini_parent_import() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "antigravity")?;
        fs::create_dir_all(home.join("safe/child"))?;
        fs::create_dir(home.join(".gemini"))?;
        symlink(home.join("safe/child"), home.join(".gemini/alias"))?;
        fs::write(home.join(".gemini/GEMINI.md"), "@./alias/../config/AGENTS.md")?;
        sync(home, "antigravity").assert().code(2);
        ensure!(!home.join(".gemini/config/AGENTS.md").exists());
        Ok(())
    }

    #[test]
    fn mutable_public_links_cannot_publish_private_rules() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let root = home.join(".config/claudius");
        let source = overlay(home, "codex")?;
        let rules = root.join("rules");
        let first = rules.join("first.md");
        fs::remove_file(&first)?;
        fs::hard_link(&source, &first)?;
        sync(home, "claude").assert().code(2);
        fs::remove_file(&first)?;
        fs::write(&first, "# New")?;
        fs::rename(&rules, home.join("public"))?;
        symlink(source.parent().context("private directory")?, &rules)?;
        fs::write(root.join("global_context.toml"), "rules=['first']")?;
        sync(home, "claude").assert().code(2);
        fs::remove_file(&rules)?;
        symlink(home.join("public"), &rules)?;
        sync(home, "claude").assert().success();
        ensure!(fs::read_to_string(home.join(".claude/CLAUDE.md"))?.contains("# New"));
        Ok(())
    }

    #[test]
    fn routing_checks_selected_writes_against_other_readers() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "antigravity")?;
        for var in ["CODEX_HOME", "OPENCODE_CONFIG_DIR"] {
            sync(home, "antigravity").env(var, home.join(".gemini/config")).assert().code(2);
        }
        ensure!(!home.join(".gemini").exists());
        sync(home, "opencode")
            .env("CODEX_HOME", home.join(".gemini"))
            .assert()
            .success();
        sync(home, "codex")
            .env("OPENCODE_CONFIG_DIR", home.join(".gemini"))
            .assert()
            .success();
        Ok(())
    }

    fn local_guard(home: &Path) -> Result<()> {
        fs::create_dir_all(home.join(".claude"))?;
        fs::write(home.join(".claude/AGENTS.md"), "Use shared instructions only.\n")?;
        Ok(())
    }

    #[test]
    fn opencode_jsonc_trailing_commas_are_accepted() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::write(
            home.join("workspace/opencode.jsonc"),
            r#"{"instructions":["local.md",], /* comment */}"#,
        )?;
        sync(home, "all").assert().success();
        sync(home, "all").arg("--check").assert().success();
        Ok(())
    }

    #[test]
    fn reject_extra_gemini_roots_and_url_like_file_substitutions() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        sync(home, "codex")
            .env("OPENCODE_CONFIG_CONTENT", r#"{"prompt":"{file:http://AGENTS.md}"}"#)
            .assert()
            .code(2);
        fs::create_dir(home.join(".gemini"))?;
        fs::write(
            home.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"AGENTS.md","includeDirectories":["~/.codex"],"loadMemoryFromIncludeDirectories":true}}"#,
        )?;
        sync(home, "codex").assert().code(2);
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn gemini_imports_preserve_non_ascii_whitespace() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".gemini"))?;
        symlink("config/AGENTS.md", home.join(".gemini/private\u{a0}copy.md"))?;
        fs::write(home.join(".config/claudius/rules/first.md"), "@./private\u{a0}copy.md")?;
        overlay(home, "antigravity")?;
        sync(home, "all").assert().code(2);
        Ok(())
    }

    #[test]
    fn opencode_substitutions_and_reader_imports_are_checked() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        fs::write(home.join("extra.md"), "@~/.codex/AGENTS.md")?;
        for json in [
            r#"{"agent":{"example":{"system":"{file:~/.codex/AGENTS.md}"}}}"#,
            r#"{"instructions":["~/extra.md"]}"#,
        ] {
            sync(home, "codex").env("OPENCODE_CONFIG_CONTENT", json).assert().code(2);
            ensure!(!home.join(".codex").exists());
        }
        Ok(())
    }

    #[test]
    fn shared_private_scope_and_unknown_directories_fail_closed() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "shared")?;
        let dest = home.join("workspace/config");
        sync(home, "opencode").env("OPENCODE_CONFIG_DIR", &dest).assert().code(2);
        ensure!(!dest.exists());
        let root = home.join(".config/claudius/rules.private");
        fs::write(root.join("README.md"), "ignored")?;
        sync(home, "codex").arg("--dry-run").assert().success();
        fs::create_dir(root.join("claude"))?;
        sync(home, "codex")
            .assert()
            .code(2)
            .stderr(predicate::str::contains("claude-code"));
        Ok(())
    }

    #[test]
    fn oversized_inputs_and_profile_only_limits_are_rejected() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let rule = home.join(".config/claudius/rules/first.md");
        fs::create_dir(home.join(".codex"))?;
        fs::write(
            home.join(".codex/config.toml"),
            "[profiles.large]\nproject_doc_max_bytes=65536",
        )?;
        fs::write(&rule, "x".repeat(40000))?;
        sync(home, "codex").assert().code(2);
        fs::write(&rule, "HEAD@{1} pkg@*")?;
        sync(home, "codex").assert().success();
        fs::File::create(home.join(".codex/AGENTS.md"))?.set_len(4_194_305)?;
        sync(home, "codex").arg("--check").assert().code(2);
        fs::File::create(rule)?.set_len(4_194_305)?;
        sync(home, "gemini").arg("--dry-run").assert().code(2);
        Ok(())
    }

    #[test]
    fn codex_budget_and_fallback_readers_are_enforced() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".codex"))?;
        let config = home.join(".codex/config.toml");
        fs::write(
            &config,
            "project_doc_fallback_filenames = ['TEAM.md']\nproject_doc_max_bytes = 32",
        )?;
        symlink(home.join(".gemini/config/AGENTS.md"), home.join("workspace/TEAM.md"))?;
        sync(home, "antigravity").assert().code(2);
        sync(home, "codex").assert().code(2);
        fs::remove_file(&config)?;
        fs::write(home.join(".config/claudius/rules/first.md"), "x".repeat(32768))?;
        sync(home, "codex").assert().code(2);
        fs::write(config, "project_doc_max_bytes = 65536")?;
        sync(home, "codex").assert().success();
        sync(home, "codex").arg("--check").assert().success();
        Ok(())
    }

    #[test]
    fn opencode_accepts_empty_overrides_and_its_own_native_reader() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        sync(home, "opencode")
            .env("OPENCODE_CONFIG", "")
            .env("OPENCODE_CONFIG_CONTENT", "")
            .assert()
            .success();
        let native = r#"{"instructions":["~/.config/opencode/AGENTS.md"]}"#;
        for mode in ["--dry-run", "--check"] {
            sync(home, "opencode")
                .env("OPENCODE_CONFIG_CONTENT", native)
                .arg(mode)
                .assert()
                .success();
        }
        sync(home, "opencode")
            .env("OPENCODE_CONFIG_CONTENT", native)
            .env("CODEX_HOME", home.join(".config/opencode"))
            .assert()
            .code(2);
        Ok(())
    }

    #[test]
    fn workspace_private_links_and_all_rendered_imports_are_checked() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let private = overlay(home, "codex")?;
        let ws = home.join("workspace");
        fs::create_dir(ws.join(".gemini"))?;
        fs::write(
            ws.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"instructions.json"}}"#,
        )?;
        let reader = ws.join("instructions.json");
        symlink(private, &reader)?;
        sync(home, "codex").assert().code(2);
        fs::remove_file(reader)?;
        fs::write(home.join(".config/claudius/rules/first.md"), "@~/.claude/CLAUDE.md")?;
        for agent in ["codex", "opencode"] {
            sync(home, agent).assert().code(2);
        }
        Ok(())
    }

    #[test]
    fn configured_opencode_readers_cannot_import_private_rules() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "claude-code")?;
        sync(home, "opencode").assert().success();
        local_guard(home)?;
        for pattern in [
            "~/.config/claudius/rules.private/claude-code/first.md",
            "~/.claude/CLAUDE.md",
            "~/.claude/*.md",
            "**/CLAUDE.md",
        ] {
            fs::write(
                home.join(".config/opencode/opencode.jsonc"),
                format!(r#"{{"instructions":["{pattern}"]}}"#),
            )?;
            sync(home, "claude").assert().code(2);
            ensure!(!home.join(".claude/CLAUDE.md").exists());
        }
        Ok(())
    }

    #[test]
    fn codex_model_instructions_and_opencode_profiles_are_checked() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let profile = home.join("custom");
        local_guard(home)?;
        overlay(home, "claude-code")?;
        sync(home, "opencode").env("OPENCODE_CONFIG_DIR", &profile).assert().success();
        sync(home, "claude").env("OPENCODE_CONFIG_DIR", &profile).assert().code(2);
        sync(home, "opencode").assert().success();
        sync(home, "claude")
            .env("OPENCODE_CONFIG_DIR", &profile)
            .arg("--check")
            .assert()
            .code(1);
        fs::create_dir(home.join(".codex"))?;
        let config = home.join(".codex/config.toml");
        for body in [
            "model_instructions_file = '~/.claude/CLAUDE.md'",
            "[profiles.local]\nmodel_instructions_file = '../.claude/CLAUDE.md'",
        ] {
            fs::write(&config, body)?;
            sync(home, "claude").assert().code(2);
            ensure!(!home.join(".claude/CLAUDE.md").exists());
        }
        Ok(())
    }

    #[test]
    fn claude_private_requires_native_opencode_file() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "claude-code")?;
        sync(home, "claude").assert().code(2);
        ensure!(!home.join(".claude").exists());
        sync(home, "opencode").assert().success();
        sync(home, "claude-code").assert().code(2);
        local_guard(home)?;
        sync(home, "claude-code").assert().success();
        ensure!(fs::read_to_string(home.join(".claude/CLAUDE.md"))?.contains("scoped instruction"));
        Ok(())
    }

    #[test]
    fn nested_targets_are_rejected_before_staging() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        sync(home, "all")
            .env("CLAUDE_CONFIG_DIR", home.join(".codex/AGENTS.md"))
            .assert()
            .code(2);
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn gemini_global_file_is_discovered_across_workspace_overrides() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let agents = r#"{"context":{"fileName":"AGENTS.md"}}"#;
        let gemini = r#"{"context":{"fileName":["GEMINI.md"]}}"#;
        fs::create_dir(home.join(".gemini"))?;
        let file = home.join(".gemini/GEMINI.md");
        fs::write(home.join("defaults.json"), agents)?;
        sync(home, "gemini").assert().success();
        ensure!(file.is_file());
        fs::remove_file(&file)?;
        fs::write(home.join(".gemini/settings.json"), gemini)?;
        sync(home, "gemini").assert().success();
        fs::remove_file(home.join(".gemini/GEMINI.md"))?;
        fs::write(home.join("system.json"), agents)?;
        sync(home, "gemini").assert().success();
        ensure!(file.is_file());
        Ok(())
    }

    #[test]
    fn shared_discovery_checks_unmanaged_headings_and_accepts_empty_blocks() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir_all(home.join(".gemini/config"))?;
        let file = home.join(".gemini/GEMINI.md");
        fs::write(&file, "# First")?;
        sync(home, "antigravity").assert().code(2);
        let code = "#!/bin/sh\n#include <stdio.h>\n####### example";
        fs::write(&file, code)?;
        fs::write(home.join(".config/claudius/rules/first.md"), code)?;
        sync(home, "gemini").assert().success();
        fs::write(
            home.join(".gemini/config/AGENTS.md"),
            "<!-- claudius:managed:start -->\n\n<!-- claudius:managed:end -->",
        )?;
        sync(home, "all").assert().success();
        sync(home, "all").arg("--check").assert().success();
        Ok(())
    }

    #[test]
    fn invalid_application_config_is_not_drift() -> Result<()> {
        let dir = setup()?;
        fs::write(dir.path().join(".config/claudius/config.toml"), "broken = [")?;
        sync(dir.path(), "all").arg("--check").assert().code(2);
        Ok(())
    }
    #[test]
    fn reject_reader_aliases_even_before_output_exists() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        overlay(home, "opencode")?;
        let native = home.join(".config/opencode");
        let reader = home.join(".codex");
        symlink(".config/opencode", &reader)?;
        sync(home, "opencode").assert().code(2);
        fs::remove_file(&reader)?;
        fs::create_dir(&reader)?;
        symlink("../.config/opencode/AGENTS.md", reader.join("AGENTS.md"))?;
        sync(home, "opencode").assert().code(2);
        ensure!(!native.exists());
        fs::remove_file(reader.join("AGENTS.md"))?;
        sync(home, "claude")
            .env("CLAUDE_CONFIG_DIR", reader.join("AGENTS.md"))
            .assert()
            .code(2);
        ensure!(!reader.join("AGENTS.md").exists());
        Ok(())
    }

    #[test]
    fn check_gemini_descendants_and_claude_rules() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        let project = home.join("project");
        fs::create_dir_all(project.join(".gemini"))?;
        fs::write(
            project.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"AGENTS.md"}}"#,
        )?;
        sync(home, "codex")
            .current_dir(&project)
            .env("CODEX_HOME", project.join("child"))
            .assert()
            .code(2);
        let rules = home.join(".claude/rules");
        sync(home, "codex").env("CODEX_HOME", &rules).assert().code(2);
        fs::create_dir_all(rules.join("nested"))?;
        let file = rules.join("nested/reader.md");
        symlink(home.join(".codex/AGENTS.md"), &file)?;
        sync(home, "codex").assert().code(2);
        fs::remove_file(&file)?;
        fs::write(file, "@~/.codex/AGENTS.md")?;
        sync(home, "codex").assert().code(2);
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn reject_public_destination_in_workspace_before_creation() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let codex = home.join("workspace/tools");
        sync(home, "codex").env("CODEX_HOME", &codex).assert().code(2);
        ensure!(!codex.exists());
        Ok(())
    }

    #[test]
    fn opencode_global_base_applies_to_inline_configuration() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        sync(home, "codex")
            .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1")
            .env("OPENCODE_CONFIG_CONTENT", r#"{"instructions":["../../.codex/AGENTS.md"]}"#)
            .assert()
            .code(2);
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn public_target_outside_workspace_cannot_alias_descendant_settings() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let codex = home.join(".codex");
        let gemini = home.join("workspace/child/.gemini");
        fs::create_dir_all(&codex)?;
        fs::create_dir_all(&gemini)?;
        let target = codex.join("AGENTS.md");
        fs::write(&target, "{}")?;
        symlink(&target, gemini.join("settings.json"))?;
        sync(home, "codex").env("CODEX_HOME", &codex).assert().code(2);
        ensure!(fs::read_to_string(target)? == "{}");
        Ok(())
    }

    #[test]
    fn nested_agent_settings_select_additional_readers() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        let child = home.join("workspace/child");
        fs::create_dir_all(child.join(".gemini"))?;
        fs::create_dir_all(child.join(".codex"))?;
        fs::create_dir_all(child.join(".opencode"))?;
        fs::write(child.join("TEAM.md"), "@~/.codex/AGENTS.md")?;
        for (name, body) in [
            (".gemini/settings.json", r#"{"context":{"fileName":"TEAM.md"}}"#),
            ("opencode.json", r#"{"instructions":["TEAM.md"]}"#),
            (".opencode/opencode.jsonc", r#"{"instructions":["TEAM.md"]}"#),
            (".codex/config.toml", "project_doc_fallback_filenames = ['TEAM.md']"),
        ] {
            let file = child.join(name);
            fs::write(&file, body)?;
            sync(home, "codex").arg("--dry-run").assert().code(2);
            fs::remove_file(file)?;
        }
        sync(home, "codex").assert().success();
        Ok(())
    }

    #[test]
    fn named_codex_profiles_restrict_imports_and_budget() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "opencode")?;
        let custom = home.join("custom");
        fs::create_dir(&custom)?;
        let profile = custom.join("deep-review.config.toml");
        fs::write(&profile, "model_instructions_file = '~/.config/opencode/AGENTS.md'")?;
        sync(home, "opencode").env("CODEX_HOME", &custom).assert().code(2);
        fs::write(&profile, "project_doc_max_bytes = 16")?;
        sync(home, "codex").env("CODEX_HOME", &custom).assert().code(2);
        fs::write(&profile, "project_doc_max_bytes = 65536")?;
        fs::write(home.join(".config/claudius/rules/first.md"), "x".repeat(32768))?;
        sync(home, "codex").env("CODEX_HOME", &custom).assert().code(2);
        ensure!(!custom.join("AGENTS.md").exists());
        Ok(())
    }

    #[test]
    fn nested_claude_rules_report_the_import_origin_only() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        let rules = home.join("workspace/child/.claude/rules/nested");
        fs::create_dir_all(&rules)?;
        let file = rules.join("example.md");
        fs::write(&file, "sensitive sample @~/.codex/AGENTS.md")?;
        sync(home, "codex")
            .assert()
            .code(2)
            .stderr(predicate::str::contains(file.display().to_string()))
            .stderr(predicate::str::contains("sensitive sample").not());
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn existing_private_target_cannot_be_a_nested_fallback() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "opencode")?;
        let child = home.join("workspace/child");
        fs::create_dir(&child)?;
        let path = home.join(".config/opencode/AGENTS.md");
        sync(home, "opencode").assert().success();
        let original = fs::read(&path)?;
        fs::create_dir_all(home.join(".codex"))?;
        fs::write(home.join(".codex/config.toml"), "project_doc_fallback_filenames = ['TEAM.md']")?;
        symlink(&path, child.join("TEAM.md"))?;
        sync(home, "opencode").assert().code(2);
        ensure!(fs::read(path)? == original);
        Ok(())
    }

    #[test]
    fn nested_readers_cannot_import_an_external_private_target() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        let child = home.join("workspace/nested/project");
        fs::create_dir_all(&child)?;
        let reader = child.join("GEMINI.md");
        symlink(home.join(".codex/AGENTS.md"), &reader)?;
        sync(home, "codex").assert().code(2);
        fs::remove_file(&reader)?;
        fs::write(&reader, "@./notes.md")?;
        fs::write(child.join("notes.md"), "@~/.codex/AGENTS.md")?;
        sync(home, "codex").arg("--dry-run").assert().code(2);
        fs::remove_file(reader)?;
        fs::create_dir_all(home.join(".gemini"))?;
        fs::write(home.join(".gemini/settings.json"), r#"{"context":{"fileName":"notes.md"}}"#)?;
        sync(home, "codex").arg("--check").assert().code(2);
        ensure!(!home.join(".codex").exists());
        fs::write(child.join("notes.md"), "ordinary text")?;
        let link = child.join("linked");
        symlink(home.join(".codex"), &link)?;
        sync(home, "codex").assert().code(2);
        fs::remove_file(&link)?;
        symlink(home, &link)?;
        sync(home, "codex")
            .assert()
            .code(2)
            .stderr(predicate::str::contains(link.display().to_string()));
        fs::remove_file(link)?;
        sync(home, "codex").assert().success();
        Ok(())
    }

    #[test]
    fn descendant_alias_and_managed_policy_import_block_private_writes() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        let child = home.join("workspace/child");
        fs::create_dir(&child)?;
        symlink("AGENTS.md", child.join("GEMINI.md"))?;
        sync(home, "codex").env("CODEX_HOME", &child).assert().code(2);
        ensure!(!child.join("AGENTS.md").exists());
        let policy = home.join("managed");
        fs::create_dir(&policy)?;
        fs::write(policy.join("CLAUDE.md"), "@~/.codex/AGENTS.md")?;
        sync(home, "codex")
            .env("CLAUDIUS_CLAUDE_CODE_MANAGED_DIR", &policy)
            .assert()
            .code(2);
        Ok(())
    }

    #[test]
    fn reject_unverifiable_imports_before_first_sync() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let source = overlay(home, "codex")?;
        let rule = home.join(".config/claudius/rules/first.md");
        fs::create_dir(home.join(".gemini"))?;
        symlink(&source, home.join(".gemini/private@copy.md"))?;
        fs::hard_link(&source, home.join(".gemini/link.md"))?;
        for name in ["./private@copy.md", "./link.md", "/tmp/claudius-missing-context.md"] {
            fs::write(&rule, format!("@{name}"))?;
            sync(home, "gemini").assert().code(2);
            ensure!(!home.join(".gemini/GEMINI.md").exists());
        }
        Ok(())
    }

    #[test]
    fn ordinary_workspace_imports_are_traversed() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let ws = home.join("workspace");
        fs::write(ws.join("CLAUDE.md"), "@AGENTS.md")?;
        fs::write(ws.join("AGENTS.md"), "shared")?;
        fs::write(ws.join("opencode.json"), r#"{"instructions":["AGENTS.md"]}"#)?;
        sync(home, "all").assert().success();
        fs::write(ws.join("AGENTS.md"), "@~/.codex/AGENTS.md")?;
        sync(home, "all").assert().code(2);
        Ok(())
    }

    #[test]
    fn literal_import_keeps_trailing_punctuation() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".gemini"))?;
        symlink("config/AGENTS.md", home.join(".gemini/private."))?;
        fs::write(home.join(".config/claudius/rules/first.md"), "@./private.")?;
        overlay(home, "antigravity")?;
        sync(home, "all").assert().code(2);
        ensure!(!home.join(".gemini/GEMINI.md").exists());
        Ok(())
    }

    #[test]
    fn workspace_and_ancestor_readers_cannot_receive_private_overlays() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let project = home.join("project");
        let child = project.join("child");
        fs::create_dir_all(project.join(".gemini"))?;
        fs::create_dir(&child)?;
        overlay(home, "codex")?;
        fs::write(
            project.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"AGENTS.md"}}"#,
        )?;
        for base in [&project, &child] {
            sync(home, "codex").current_dir(&child).env("CODEX_HOME", base).assert().code(2);
            ensure!(!base.join("AGENTS.md").exists());
        }
        Ok(())
    }

    #[test]
    fn imports_protect_unselected_targets_and_private_sources() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "codex")?;
        for path in ["~/.codex/AGENTS.md", "~/.config/claudius/rules.private/codex/first.md"] {
            fs::write(home.join(".config/claudius/rules/first.md"), format!("@{path}"))?;
            sync(home, "gemini").assert().code(2);
            ensure!(!home.join(".gemini/GEMINI.md").exists());
        }
        Ok(())
    }

    #[test]
    fn workspace_instruction_imports_ignore_filename_extension() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".gemini"))?;
        fs::write(
            home.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"instructions.json"}}"#,
        )?;
        fs::write(home.join("instructions.json"), "@./.codex/AGENTS.md")?;
        sync(home, "codex").assert().code(2);
        Ok(())
    }

    #[test]
    fn native_imports_check_existing_and_rendered_instructions() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".claude"))?;
        overlay(home, "codex")?;
        fs::write(home.join(".claude/CLAUDE.md"), "@./more.md")?;
        fs::write(home.join(".claude/more.md"), "@../.codex/AGENTS.md")?;
        sync(home, "codex").assert().code(2);
        ensure!(!home.join(".codex").exists());
        fs::write(home.join(".claude/more.md"), "ordinary text")?;
        overlay(home, "antigravity")?;
        fs::write(home.join(".config/claudius/rules/first.md"), "@./config/AGENTS.md")?;
        sync(home, "all").assert().code(2);
        ensure!(!home.join(".gemini").exists());
        Ok(())
    }

    #[test]
    fn reject_dynamic_gemini_discovery() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        sync(home, "codex").env("GEMINI_CLI_HOME", home.join("job")).assert().code(2);
        fs::create_dir(home.join(".gemini"))?;
        fs::write(
            home.join(".gemini/settings.json"),
            r#"{"context":{"fileName":"$CONTEXT_FILE"}}"#,
        )?;
        sync(home, "all").env("CONTEXT_FILE", "config/AGENTS.md").assert().code(2);
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[test]
    fn native_config_links_are_protected() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let target = home.join(".gemini/config/AGENTS.md");
        fs::create_dir_all(home.join(".gemini/config"))?;
        fs::create_dir_all(home.join(".gemini/antigravity-cli"))?;
        fs::write(&target, "{}")?;
        for file in [
            ".gemini/config/mcp_config.json",
            ".gemini/antigravity-cli/settings.json",
            ".claude.json",
            ".config/claudius/mcpServers.json",
        ] {
            let path = home.join(file);
            symlink(&target, &path)?;
            sync(home, "antigravity").assert().code(2);
            ensure!(fs::read_to_string(&target)? == "{}");
            fs::remove_file(path)?;
        }
        Ok(())
    }

    #[test]
    fn application_config_alias_without_xdg_is_protected() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let target = home.join(".codex/AGENTS.md");
        fs::create_dir(home.join(".codex"))?;
        fs::write(&target, "# application settings")?;
        let config = if cfg!(target_os = "macos") {
            home.join("Library/Application Support/claudius")
        } else {
            home.join(".config/claudius")
        };
        fs::create_dir_all(&config)?;
        symlink(&target, config.join("config.toml"))?;
        sync(home, "codex")
            .env_remove("XDG_CONFIG_HOME")
            .assert()
            .code(2)
            .stderr(predicate::str::contains("overlaps rule sources or configuration"));
        ensure!(fs::read_to_string(target)? == "# application settings");
        Ok(())
    }

    #[test]
    fn protect_linked_configuration_and_fallback() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let gemini = home.join(".gemini");
        fs::create_dir(&gemini)?;
        let target = gemini.join("GEMINI.md");
        fs::write(&target, "{}")?;
        symlink(&target, gemini.join("settings.json"))?;
        sync(home, "gemini").assert().code(2);
        ensure!(fs::read_to_string(target)? == "{}");

        let custom = home.join("custom");
        symlink(&custom, home.join(".claude"))?;
        overlay(home, "claude-code")?;
        sync(home, "claude").env("CLAUDE_CONFIG_DIR", &custom).assert().code(2);
        ensure!(!custom.exists());
        Ok(())
    }

    #[test]
    fn protect_resolved_source_trees() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        let root = home.join(".config/claudius");
        let public = home.join("public");
        fs::rename(root.join("rules"), &public)?;
        symlink(&public, root.join("rules"))?;
        fs::write(public.join("AGENTS.md"), "original")?;
        fs::write(root.join("global_context.toml"), "rules=['AGENTS']")?;
        for path in [&public, &root.join("rules.private/codex")] {
            sync(home, "codex").env("CODEX_HOME", path).assert().code(2);
        }
        ensure!(fs::read_to_string(public.join("AGENTS.md"))? == "original");
        ensure!(!root.join("rules.private").exists());
        Ok(())
    }

    #[test]
    fn gemini_comments_and_duplicate_checks_cover_all_discovered_files() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let gemini = home.join(".gemini");
        fs::create_dir_all(gemini.join("config"))?;
        fs::write(
            gemini.join("settings.json"),
            r#"{
        // Keep URLs intact
        "url":"https://example.org/", /* context */
        "context":{"fileName":"AGENTS.md"}
    }"#,
        )?;
        sync(home, "gemini").arg("--dry-run").assert().success();
        let empty = "<!-- claudius:managed:start -->\n\n<!-- claudius:managed:end -->";
        for (name, body) in [
            ("GEMINI.md", "# First".to_owned()),
            ("AGENTS.md", "# First".to_owned()),
            ("config/AGENTS.md", format!("{empty}\n# First")),
            ("config/AGENTS.md", format!("# First\n{empty}")),
        ] {
            let path = gemini.join(name);
            fs::write(&path, body)?;
            for agent in ["gemini", "antigravity", "all"] {
                sync(home, agent).arg("--dry-run").assert().code(2);
            }
            fs::remove_file(path)?;
        }
        sync(home, "all").assert().success();
        ensure!(gemini.join("GEMINI.md").is_file());
        Ok(())
    }

    #[test]
    fn ignore_code_examples_on_both_sides_of_heading_check() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".codex"))?;
        fs::write(
            home.join(".codex/AGENTS.md"),
            "~~~sh\n# First\n~~~\n\n    # Second\n\n# Example",
        )?;
        fs::write(
            home.join(".config/claudius/rules/first.md"),
            "# First\n\n```sh\n# Example\n```",
        )?;
        sync(home, "codex").assert().success();
        Ok(())
    }
    #[test]
    fn linked_private_scope_is_rejected_for_every_agent() -> Result<()> {
        let dir = setup()?;
        let home = dir.path();
        let root = home.join(".config/claudius");
        let scope = root.join("rules.private/codex");
        fs::create_dir(root.join("rules.private"))?;
        fs::rename(root.join("rules"), home.join("external"))?;
        symlink(home.join("external"), &scope)?;
        symlink(scope, root.join("rules"))?;
        sync(home, "gemini").assert().code(2);
        ensure!(!home.join(".gemini").exists());
        Ok(())
    }

    #[test]
    fn codex_override_is_a_reader_and_blocks_inactive_updates() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".codex"))?;
        let file = home.join(".codex/AGENTS.override.md");
        fs::write(&file, "active")?;
        sync(home, "codex").arg("--check").assert().code(2);
        sync(home, "all").assert().code(2);
        ensure!(!home.join(".codex/AGENTS.md").exists());
        fs::remove_file(&file)?;
        symlink("../.config/opencode/AGENTS.md", file)?;
        sync(home, "opencode").assert().code(2);
        Ok(())
    }

    #[test]
    fn configured_gemini_readers_and_shared_headings() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let workspace = home.join("project");
        fs::create_dir_all(workspace.join(".gemini"))?;
        let settings = workspace.join(".gemini/settings.json");
        fs::write(&settings, r#"{"context":{"fileName":["config/AGENTS.md"]}}"#)?;
        overlay(home, "antigravity")?;
        sync(home, "all").current_dir(&workspace).assert().code(2);
        ensure!(!home.join(".gemini").exists());
        fs::create_dir(home.join(".gemini"))?;
        fs::write(overlay(home, "shared")?, "# Shared")?;
        fs::write(&settings, r#"{"context":{"fileName":"custom.md"}}"#)?;
        fs::write(home.join(".gemini/custom.md"), "# Shared")?;
        sync(home, "all").current_dir(&workspace).assert().code(2);
        fs::rename(home.join(".gemini/custom.md"), home.join(".gemini/AGENTS.md"))?;
        sync(home, "all").assert().code(2);
        Ok(())
    }

    #[test]
    fn missing_unicode_directory_aliases_are_rejected() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        overlay(home, "opencode")?;
        let first = home.join("test-\u{e9}");
        let second = home.join("test-e\u{301}");
        sync(home, "opencode")
            .env("CODEX_HOME", &first)
            .env("OPENCODE_CONFIG_DIR", &second)
            .assert()
            .code(2)
            .stderr(predicate::str::contains("overlaps codex"))
            .stderr(predicate::str::contains(first.display().to_string()))
            .stderr(predicate::str::contains(second.display().to_string()));
        ensure!(!first.exists() && !second.exists());
        Ok(())
    }

    #[test]
    fn allow_linked_home_but_reject_case_aliases() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let alias = home.join("alias");
        symlink(home, &alias)?;
        sync(&alias, "all").assert().success();
        overlay(home, "claude-code")?;
        local_guard(home)?;
        sync(&alias, "claude").assert().success();
        sync(home, "antigravity")
            .env("OPENCODE_CONFIG_DIR", home.join(".GEMINI/config"))
            .assert()
            .code(2);
        fs::remove_file(home.join(".config/opencode/AGENTS.md"))?;
        overlay(home, "claude-code")?;
        sync(home, "claude")
            .env("CLAUDE_CONFIG_DIR", home.join(".CLAUDE"))
            .assert()
            .code(2);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn labeled_private_file_still_checks_macos_acl() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        let file = overlay(home, "codex")?;
        ensure!(std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "security.selinux", "test"])
            .arg(&file)
            .status()?
            .success());
        ensure!(std::process::Command::new("/bin/chmod")
            .args(["+a", "everyone allow read"])
            .arg(&file)
            .status()?
            .success());
        sync(home, "codex")
            .assert()
            .code(2)
            .stderr(predicate::str::contains("Cannot preserve macOS ACL"));
        ensure!(!home.join(".codex").exists());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn protect_extended_attributes_when_supported() -> Result<()> {
        let dir = writable_fixture!();
        let home = dir.path();
        fs::create_dir(home.join(".codex"))?;
        let path = home.join(".codex/AGENTS.md");
        fs::write(&path, "original")?;
        match rustix::fs::setxattr(&path, "user.test", b"value", rustix::fs::XattrFlags::empty()) {
            Ok(()) => {
                fs::create_dir_all(home.join(".gemini/config"))?;
                let alternate = home.join(".gemini/config/GEMINI.md");
                fs::rename(&path, &alternate)?;
                sync(home, "gemini").assert().success();
                fs::rename(&alternate, &path)?;
                sync(home, "codex")
                    .assert()
                    .code(2)
                    .stderr(predicate::str::contains("Cannot preserve extended attributes"));
            },
            Err(rustix::io::Errno::NOTSUP) => {
                // A sandbox may allow listing but forbid creating attributes.
                ensure!(rustix::fs::flistxattr_query(fs::File::open(&path)?)? == 0);
                sync(home, "codex").arg("--check").assert().code(1);
            },
            Err(err) => return Err(err.into()),
        }
        ensure!(fs::read_to_string(path)? == "original");
        Ok(())
    }
}
