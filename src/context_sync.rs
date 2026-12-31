//! Declarative global instructions. Only the managed range is UTF-8.
use crate::{agent_paths, cli::SyncContextArgs, Config};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

const START: &str = "<!-- claudius:managed:start -->";
const END: &str = "<!-- claudius:managed:end -->";
const PRIVATE: &str = "<!-- claudius:private:";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    rules: Vec<String>,
}

fn read_rule(path: &Path) -> Result<String> {
    ensure!(fs::metadata(path)?.is_file(), "Expected a regular rule file");
    let body = fs::read_to_string(path)?;
    ensure!(
        !body.trim().is_empty() && !body.contains("claudius:managed:") && !body.contains(PRIVATE),
        "Empty rule or reserved marker"
    );
    Ok(body.trim_end_matches(['\r', '\n']).to_owned())
}

fn public_rules(root: &Path) -> Result<String> {
    let source = fs::read_to_string(root.join("global_context.toml"))
        .context("Cannot read global_context.toml")?;
    let manifest: Manifest =
        toml::from_str(&source).map_err(|_| anyhow::anyhow!("Invalid global_context.toml"))?;
    ensure!(!manifest.rules.is_empty(), "Empty global rule list");
    let mut seen = BTreeSet::new();
    let mut rules = Vec::new();
    let public = root.join("rules").canonicalize()?;
    let private = root.canonicalize()?.join("rules.private");
    ensure!(!public.starts_with(&private), "Public directory resolves into private rules");
    for name in manifest.rules {
        ensure!(
            !name.is_empty()
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Invalid rule name"
        );
        ensure!(seen.insert(name.clone()), "Duplicate rule name");
        // Home Manager links public rules into the immutable store. Do not
        // follow a public rule into a sibling private overlay.
        let path = public
            .join(format!("{name}.md"))
            .canonicalize()
            .with_context(|| format!("Cannot resolve public rule {name}"))?;
        ensure!(
            !path.starts_with(&private)
                && (path.starts_with("/nix/store")
                    || (path.starts_with(&public) && fs::metadata(&path)?.nlink() == 1)),
            "Unsafe public rule path or hard link"
        );
        rules.push(read_rule(&path).with_context(|| format!("Cannot load public rule {name}"))?);
    }
    Ok(rules.join("\n\n"))
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn private_rules(root: &Path, scope: &str) -> Result<Vec<String>> {
    let dir = root.join("rules.private");
    let mut rules = Vec::new();
    for path in [&dir, &dir.join(scope)] {
        let Some(meta) = metadata(path)? else { return Ok(rules) };
        ensure!(meta.is_dir(), "Unsafe private rule directory");
    }
    let mut paths = fs::read_dir(dir.join(scope))?
        .map(|e| e.map(|item| item.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths {
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.is_file() && meta.nlink() == 1, "Unsafe private source");
        let id = path.file_stem().and_then(|s| s.to_str()).context("Invalid private rule name")?;
        ensure!(
            id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Invalid private rule name"
        );
        rules.push(format!("{PRIVATE}{scope}/{id} -->\n{}", read_rule(&path)?));
    }
    Ok(rules)
}

fn gemini_file(home: &Path) -> Result<PathBuf> {
    let dir = home.join(".gemini");
    for settings in [
        agent_paths::gemini_cli_system_settings_path(),
        dir.join("settings.json"),
        agent_paths::gemini_cli_system_defaults_path(),
    ] {
        if !settings.try_exists()? {
            continue;
        }
        let mut json = fs::read_to_string(settings)?;
        json_strip_comments::strip_comments_in_place(&mut json)
            .context("Invalid Gemini settings")?;
        let value: serde_json::Value =
            serde_json::from_str(&json).context("Invalid Gemini settings")?;
        let Some(setting) = value.pointer("/context/fileName") else { continue };
        let name = match setting {
            serde_json::Value::Array(names) if names.len() == 1 => {
                names.first().and_then(serde_json::Value::as_str)
            },
            single => single.as_str(),
        };
        return match name {
            Some("AGENTS.md") => Ok(dir.join("AGENTS.md")),
            Some("GEMINI.md") => Ok(dir.join("GEMINI.md")),
            _ => bail!("Expected a single supported Gemini context filename"),
        };
    }
    Ok(dir.join("GEMINI.md"))
}

struct Target {
    agent: &'static str,
    path: PathBuf,
    common: bool,
}

fn targets(home: &Path, requested: &str, common: &str) -> Result<Vec<Target>> {
    let mut result = Vec::new();
    let selected = if requested == "claude" { "claude-code" } else { requested };
    let wants = |agent| selected == "all" || selected == agent;
    let opencode = agent_paths::opencode_config_dir(home).join("AGENTS.md");
    let codex = agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.md");
    if wants("claude-code") {
        let path = agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("CLAUDE.md");
        result.push(Target { agent: "claude-code", path, common: true });
    }
    if wants("codex") {
        result.push(Target { agent: "codex", path: codex, common: true });
    }
    if wants("gemini") || wants("antigravity") {
        let path = gemini_file(home)?;
        let other = path.with_file_name(if path.ends_with("AGENTS.md") {
            "GEMINI.md"
        } else {
            "AGENTS.md"
        });
        ensure!(!has_block(&other)?, "Resolve previous Gemini managed file before switching names");
        check_dedicated(&other, common)?;
        let shared = wants("gemini") || has_block(&path)?;
        let dedicated = agent_paths::antigravity_shared_config_dir(home).join("AGENTS.md");
        if shared {
            check_dedicated(&dedicated, common)?;
            result.push(Target { agent: "gemini", path, common: true });
        } else {
            check_dedicated(&path, common)?;
        }
        if wants("antigravity") {
            result.push(Target { agent: "antigravity", path: dedicated, common: !shared });
        }
    }
    if wants("opencode") {
        result.push(Target { agent: "opencode", path: opencode, common: true });
    }
    Ok(result)
}

fn agent_dir(home: &Path, key: &str, default: &str) -> PathBuf {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map_or_else(|| home.join(default), PathBuf::from)
}

// Resolve links one component at a time: canonicalize alone fails when a
// reader links to an instruction file that will only exist after staging.
fn resolve_reader(path: &Path, budget: &mut usize) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Expected an absolute discovery path");
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            },
            Component::Normal(name) => {
                resolved.push(name);
                if metadata(&resolved)?.is_some_and(|meta| meta.is_symlink()) {
                    *budget = budget.checked_sub(1).context("Too many discovery links")?;
                    let link = fs::read_link(&resolved)?;
                    resolved.pop();
                    resolved = resolve_reader(&resolved.join(link), budget)?;
                }
            },
            _ => resolved.push(component),
        }
    }
    Ok(resolved)
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn check_paths(home: &Path, root: &Path, targets: &[Target]) -> Result<()> {
    let readers = [
        ("codex", agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.md")),
        ("opencode", agent_paths::opencode_config_dir(home).join("AGENTS.md")),
        ("gemini", home.join(".gemini/AGENTS.md")),
        ("gemini", home.join(".gemini/GEMINI.md")),
        ("antigravity", agent_paths::antigravity_shared_config_dir(home).join("AGENTS.md")),
        ("antigravity", home.join(".gemini/config/GEMINI.md")),
        ("claude-code", agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("CLAUDE.md")),
        ("claude-code", home.join(".claude/CLAUDE.md")),
    ];
    for (reader, file) in readers {
        let resolved = resolve_reader(&file, &mut 40)?;
        for target in targets {
            if reader != target.agent {
                ensure!(
                    !overlaps(&resolved, &target.path) && !overlaps(&file, &target.path),
                    "Instruction path overlaps {reader}"
                );
            }
        }
    }
    for source in [root.join("rules"), root.join("rules.private")] {
        let resolved = resolve_reader(&source, &mut 40)?;
        for target in targets {
            ensure!(
                !overlaps(&resolved, &target.path) && !overlaps(&source, &target.path),
                "Instruction path overlaps rule sources"
            );
        }
    }
    Ok(())
}
#[derive(PartialEq, Eq)]
struct Snapshot {
    bytes: Vec<u8>,
    mode: u32,
}

fn snapshot(path: &Path) -> Result<Option<Snapshot>> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
        "Expected an absolute target path without traversal"
    );
    for dir in path.ancestors().skip(1) {
        if let Some(meta) = metadata(dir)? {
            ensure!(meta.is_dir(), "Unsafe target directory");
        }
    }
    let Some(meta) = metadata(path)? else { return Ok(None) };
    ensure!(meta.is_file() && meta.nlink() == 1 && meta.mode() & 0o7000 == 0, "Unsafe target file");
    Ok(Some(Snapshot { bytes: fs::read(path)?, mode: meta.mode() & 0o777 }))
}

fn has_block(path: &Path) -> Result<bool> {
    snapshot(path)?.map_or(Ok(false), |old| Ok(bounds(&old.bytes)?.is_some()))
}

// The range excludes line endings after END, even for CRLF and files without a final newline.
fn bounds(bytes: &[u8]) -> Result<Option<(usize, usize)>> {
    let mut start = None;
    let mut end = None;
    let mut offset = 0usize;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let raw = line.strip_suffix(b"\n").unwrap_or(line);
        let text = raw.strip_suffix(b"\r").unwrap_or(raw);
        if text == START.as_bytes() && start.is_none() && end.is_none() {
            start = Some(offset);
        } else if text == END.as_bytes() && start.is_some() && end.is_none() {
            end = Some(offset.saturating_add(text.len()));
        } else if text.windows(b"claudius:managed:".len()).any(|w| w == b"claudius:managed:") {
            bail!("Malformed or duplicate context markers");
        }
        offset = offset.saturating_add(line.len());
    }
    ensure!(start.is_some() == end.is_some(), "Unpaired context marker");
    Ok(start.zip(end))
}

fn headings(markdown: &str) -> BTreeSet<String> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut result = BTreeSet::new();
    let mut current = None;
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::Heading { .. }) => current = Some(String::new()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(title) = &mut current {
                    title.push_str(&text);
                }
            },
            Event::End(TagEnd::Heading(_)) => {
                if let Some(title) = current.take() {
                    result.insert(title);
                }
            },
            _ => {},
        }
    }
    result
}

fn check_headings(old: &[u8], body: &str) -> Result<()> {
    ensure!(
        headings(&String::from_utf8_lossy(old)).is_disjoint(&headings(body)),
        "Duplicate unmanaged heading; reconcile manually before sync"
    );
    Ok(())
}

fn check_unmanaged(bytes: &[u8], start: usize, end: usize, body: &str) -> Result<()> {
    let prefix = bytes.get(..start).context("Invalid start")?;
    let suffix = bytes.get(end..).context("Invalid end")?;
    check_headings(&[prefix, suffix].concat(), body)
}

// Antigravity also discovers the Gemini file. Never append a second common block.
fn check_dedicated(path: &Path, common: &str) -> Result<()> {
    let Some(old) = snapshot(path)? else { return Ok(()) };
    if let Some((start, end)) = bounds(&old.bytes)? {
        check_unmanaged(&old.bytes, start, end, common)?;
        let managed = old.bytes.get(start..end).context("Invalid managed range")?;
        ensure!(
            std::str::from_utf8(managed)?
                .lines()
                .skip(1)
                .map(str::trim)
                .find(|line| !line.is_empty())
                .is_some_and(
                    |line| line == END || line.starts_with("<!-- claudius:private:antigravity/")
                ),
            "Reconcile standalone Antigravity rules before sharing Gemini context"
        );
    } else {
        check_headings(&old.bytes, common)?;
    }
    Ok(())
}

fn merge(old: &[u8], body: &str) -> Result<Vec<u8>> {
    let block = format!("{START}\n{body}\n{END}");
    if let Some((start, end)) = bounds(old)? {
        check_unmanaged(old, start, end, body)?;
        let (prefix, rest) = old.split_at(start);
        let (region, suffix) = rest.split_at(end.saturating_sub(start));
        let managed = std::str::from_utf8(region)?;
        for marker in managed.lines().filter(|s| s.starts_with(PRIVATE)) {
            ensure!(
                body.lines().any(|line| line == marker),
                "Private source missing; review before removing managed instructions"
            );
        }
        return Ok([prefix, block.as_bytes(), suffix].concat());
    }
    check_headings(old, body)?;
    let mut bytes = old.to_vec();
    if !old.is_empty() && !old.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(block.as_bytes());
    bytes.push(b'\n');
    Ok(bytes)
}

struct Change {
    target: Target,
    old: Option<Snapshot>,
    next: Snapshot,
}

fn plan(home: &Path, root: &Path, target: Target, common: &str) -> Result<Option<Change>> {
    let old = snapshot(&target.path)?;
    let bytes = old.as_ref().map_or(&[][..], |s| s.bytes.as_slice());
    let mode = old.as_ref().map_or(0o600, |s| s.mode);
    let mut private = private_rules(root, target.agent)?;
    if target.path == home.join(".claude/CLAUDE.md") && !private.is_empty() {
        let native = agent_paths::opencode_config_dir(home).join("AGENTS.md");
        ensure!(
            snapshot(&native)?.is_some(),
            "Create native OpenCode instructions before syncing Claude private rules"
        );
    }
    if target.agent == "gemini" {
        ensure!(
            private.is_empty(),
            "Gemini instructions are also visible to Antigravity; cannot isolate private rules"
        );
    }
    let mut pieces = Vec::new();
    if target.common {
        pieces.push(common.to_owned());
        pieces.extend(private_rules(root, "shared")?);
    }
    if !private.is_empty() || pieces.len() > 1 {
        ensure!(mode == 0o600, "Private instructions require mode 0600");
    }
    pieces.append(&mut private);
    if pieces.is_empty() && bounds(bytes)?.is_none() {
        return Ok(None);
    }
    let next = Snapshot { bytes: merge(bytes, &pieces.join("\n\n"))?, mode };
    Ok((old.as_ref() != Some(&next)).then_some(Change { target, old, next }))
}

fn stage(path: &Path, content: &Snapshot) -> Result<NamedTempFile> {
    let parent = path.parent().context("Missing target directory")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(&content.bytes)?;
    file.as_file().set_permissions(fs::Permissions::from_mode(content.mode))?;
    file.as_file().sync_all()?;
    Ok(file)
}

impl Change {
    fn apply(&self, staged_file: NamedTempFile) -> Result<()> {
        let path = &self.target.path;
        ensure!(snapshot(path)? == self.old, "Target changed during sync");
        if self.old.is_some() {
            staged_file.persist(path)?;
        } else {
            staged_file.persist_noclobber(path)?;
        }
        Ok(())
    }

    fn rollback(&self) -> Result<()> {
        let path = &self.target.path;
        ensure!(
            snapshot(path)?.as_ref() == Some(&self.next),
            "Concurrent modification during rollback"
        );
        if let Some(old) = &self.old {
            stage(path, old)?.persist(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

fn apply(changes: &[Change], backup: bool) -> Result<()> {
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.target.path;
        staged.push(stage(path, &change.next)?);
        if let Some(old) = change.old.as_ref().filter(|_| backup) {
            let mut file = tempfile::Builder::new()
                .prefix(".claudius-context-")
                .suffix(".bak")
                .tempfile_in(path.parent().context("Missing parent")?)?;
            file.write_all(&old.bytes)?;
            file.as_file().sync_all()?;
            file.keep()?;
        }
    }
    let mut written: Vec<&Change> = Vec::new();
    for (change, staged_file) in changes.iter().zip(staged) {
        if let Err(error) = change.apply(staged_file) {
            let mut failed = false;
            for prev in written.iter().rev() {
                failed |= prev.rollback().is_err();
            }
            ensure!(!failed, "Context update failed and rollback was incomplete; inspect targets");
            return Err(error).context("Context update failed; prior writes rolled back");
        }
        written.push(change);
    }
    Ok(())
}

/// Return agents whose global context differs, applying changes unless previewing.
///
/// # Errors
/// Returns an error on unsafe input, malformed markers or a failed write.
pub fn sync(args: &SyncContextArgs) -> Result<Vec<&'static str>> {
    let home = directories::BaseDirs::new().context("Missing home directory")?;
    let root = Config::get_config_dir()?;
    ensure!(root.is_absolute(), "Expected absolute configuration directory");
    let common = public_rules(&root)?;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut changes = Vec::new();
    let selected = targets(home.home_dir(), &args.agent, &common)?;
    check_paths(home.home_dir(), &root, &selected)?;
    for target in selected {
        ensure!(
            !paths
                .iter()
                .any(|path| target.path.starts_with(path) || path.starts_with(&target.path)),
            "Overlapping instruction targets"
        );
        paths.push(target.path.clone());
        let agent = target.agent;
        if let Some(change) = plan(home.home_dir(), &root, target, &common)
            .with_context(|| format!("Cannot synchronize {agent}"))?
        {
            changes.push(change);
        }
    }
    if !args.check && !args.dry_run {
        apply(&changes, args.backup)?;
    }
    Ok(changes.iter().map(|c| c.target.agent).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_ambiguous_boundaries() {
        for input in [
            format!("{END}\n{START}"),
            format!("{START}\n{END}\n{START}\n{END}"),
            format!("{START}\n{START}\n{END}"),
            format!("prose {START}\n{END}"),
            END.to_owned(),
        ] {
            assert!(merge(input.as_bytes(), "replacement").is_err());
        }
    }

    #[test]
    fn rollback_preserves_concurrent_edit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let first = root.join("first");
        let last = root.join("last");
        fs::write(&first, "original")?;
        fs::set_permissions(&first, fs::Permissions::from_mode(0o600))?;
        let mut changes = Vec::new();
        for path in [first.clone(), root.join("new"), last.clone()] {
            let target = Target { path, agent: "codex", common: true };
            changes.push(plan(&root, &root, target, "# Rule")?.context("Expected a change")?);
        }
        fs::write(&last, "concurrent edit")?;
        ensure!(apply(&changes, false).is_err());
        ensure!(fs::read_to_string(&first)? == "original");
        ensure!(fs::metadata(first)?.mode() & 0o777 == 0o600);
        ensure!(!root.join("new").exists());
        ensure!(fs::read_to_string(last)? == "concurrent edit");
        Ok(())
    }
}
