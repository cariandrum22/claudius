//! Declarative global instructions. Only the managed range is UTF-8.
use crate::{agent_paths, cli::SyncContextArgs, Config};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

const START: &str = "<!-- claudius:managed:start -->";
const END: &str = "<!-- claudius:managed:end -->";
const PRIVATE: &str = "<!-- claudius:private:";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    rules: Vec<String>,
}

// Walk the canonical directory with no-follow opens, including the final
// component. Validation and reads must use the same open file.
fn open_regular(path: &Path) -> Result<fs::File> {
    use rustix::fs::{openat, Mode, OFlags};
    let mut directory = fs::File::open("/")?;
    ensure!(path.is_absolute(), "Expected an absolute file path");
    let mut components = path.components().skip(1).peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else { bail!("Unexpected path traversal") };
        let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        if components.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        directory = openat(&directory, name, flags, Mode::empty())?.into();
    }
    ensure!(directory.metadata()?.is_file(), "Expected a regular file");
    Ok(directory)
}

const MAX_BYTES: usize = 4_194_304;

fn bounded(file: fs::File) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(u64::try_from(MAX_BYTES)?.saturating_add(1)).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Context input too large");
    Ok(bytes)
}

fn join_rules(parts: &[String]) -> Result<String> {
    let size = parts
        .iter()
        .fold(0usize, |sum, s| sum.saturating_add(s.len()))
        .saturating_add(parts.len().saturating_sub(1).saturating_mul(2));
    ensure!(size <= MAX_BYTES, "Combined context too large");
    Ok(parts.join("\n\n"))
}

fn validate_scopes(private: &Path) -> Result<()> {
    if let Some(meta) = metadata(private)? {
        ensure!(meta.is_dir(), "Unsafe private root");
        for entry in fs::read_dir(private)? {
            let item = entry?;
            let kind = item.file_type()?;
            ensure!(!kind.is_symlink(), "Linked private scope");
            ensure!(!kind.is_dir()||matches!(item.file_name().to_str(),Some("shared"|"claude-code"|"codex"|"gemini"|"antigravity"|"opencode")),
              "Unknown private scope. Expected shared, claude-code, codex, gemini, antigravity or opencode");
        }
    }
    Ok(())
}

fn check_private_access(file: &fs::File, path: &Path) -> Result<()> {
    // The lowest six Unix permission bits grant group and other access.
    ensure!(
        file.metadata()?.mode().trailing_zeros() >= 6,
        "Private source {} must restrict access to its owner (0700 directories, 0600 files)",
        path.display()
    );
    check_access(file, path)?;
    Ok(())
}

fn read_rule(path: &Path, private: bool) -> Result<String> {
    let file = open_regular(path)?;
    let meta = file.metadata()?;
    if private {
        check_private_access(&file, path)?;
    }
    ensure!(
        meta.nlink() == 1 || (!private && path.starts_with("/nix/store")),
        "Unsafe rule link count"
    );
    let body = String::from_utf8(bounded(file)?)?;
    ensure!(
        !body.trim().is_empty() && !body.contains("claudius:managed:") && !body.contains(PRIVATE),
        "Empty rule or reserved marker"
    );
    Ok(body.trim_end_matches(['\r', '\n']).to_owned())
}

fn public_rules(root: &Path) -> Result<String> {
    let source = String::from_utf8(bounded(open_regular(
        &root.join("global_context.toml").canonicalize()?,
    )?)?)?;
    let manifest: Manifest =
        toml::from_str(&source).map_err(|_| anyhow::anyhow!("Invalid global_context.toml"))?;
    ensure!(!manifest.rules.is_empty(), "Empty global rule list");
    let mut seen = BTreeSet::new();
    let mut rules = Vec::new();
    let mut total = 0usize;
    let public = root.join("rules").canonicalize()?;
    let private = root.canonicalize()?.join("rules.private");
    validate_scopes(&private)?;
    ensure!(!overlaps(&public, &private), "Public directory resolves into private rules");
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
            !overlaps(&path, &private)
                && (path.starts_with("/nix/store") || path.starts_with(&public)),
            "Unsafe public rule path or hard link"
        );
        let body =
            read_rule(&path, false).with_context(|| format!("Cannot load public rule {name}"))?;
        total = total.saturating_add(body.len());
        ensure!(total <= MAX_BYTES, "Public rules too large");
        rules.push(body);
    }
    join_rules(&rules)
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
    let mut total = 0usize;
    for path in [&dir, &dir.join(scope)] {
        let Some(meta) = metadata(path)? else { return Ok(rules) };
        ensure!(meta.is_dir(), "Unsafe private rule directory");
        check_private_access(&pin(path, false)?, path)?;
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
        let body = format!("{PRIVATE}{scope}/{id} -->\n{}", read_rule(&path, true)?);
        total = total.saturating_add(body.len());
        ensure!(total <= MAX_BYTES, "Private rules too large");
        rules.push(body);
    }
    Ok(rules)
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
        let active = home_path(home, codex.with_file_name("AGENTS.override.md"));
        ensure!(
            discovery_bytes(&active)?.is_none_or(|s| s.iter().all(u8::is_ascii_whitespace)),
            "Reconcile active Codex AGENTS.override.md before sync"
        );
        result.push(Target { agent: "codex", path: codex, common: true });
    }
    if wants("gemini") || wants("antigravity") {
        // Gemini retains GEMINI.md even when workspace settings change the
        // preferred filename. Only this shared default is stable across projects.
        let path = home.join(".gemini/GEMINI.md");
        let other = home.join(".gemini/AGENTS.md");
        let alternate = home.join(".gemini/config/GEMINI.md");
        ensure!(!has_block(&alternate)?, "Reconcile alternate Antigravity instructions");
        check_dedicated(&alternate, common)?;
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
    let physical = follow_links(path, budget)?;
    if path.components().any(|c| c == Component::ParentDir) {
        let mut lexical = PathBuf::new();
        for component in path.components() {
            if component == Component::ParentDir {
                lexical.pop();
            } else {
                lexical.push(component);
            }
        }
        ensure!(
            physical == follow_links(&lexical, &mut 40)?,
            "Ambiguous context path through symlink and parent directory"
        );
    }
    Ok(physical)
}

fn follow_links(path: &Path, budget: &mut usize) -> Result<PathBuf> {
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
                    resolved = follow_links(&resolved.join(link), budget)?;
                }
            },
            _ => resolved.push(component),
        }
    }
    Ok(resolved)
}

// Compare before creating either directory. An inode comparison alone
// cannot detect normalized aliases of missing components on APFS.
fn same_component(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    match (left.to_str(), right.to_str()) {
        (Some(a), Some(b)) => caseless::canonical_caseless_match_str(a, b),
        _ => left.eq_ignore_ascii_case(right),
    }
}

fn overlaps(a: &Path, b: &Path) -> bool {
    // Fail closed on case aliases even for missing paths. Existing aliases
    // can also have distinct spellings on a normalizing filesystem.
    let prefix = |x: &Path, y: &Path| {
        x.components()
            .zip(y.components())
            .all(|(l, r)| same_component(l.as_os_str(), r.as_os_str()))
    };
    if prefix(a, b) {
        return true;
    }
    // Existing ancestors can have different Unicode spellings even when
    // they designate the same directory and the final files do not exist.
    for left in a.ancestors() {
        let Ok(lhs) = fs::metadata(left) else { continue };
        for right in b.ancestors() {
            let Ok(rhs) = fs::metadata(right) else { continue };
            if lhs.dev() == rhs.dev()
                && lhs.ino() == rhs.ino()
                && a.strip_prefix(left)
                    .ok()
                    .zip(b.strip_prefix(right).ok())
                    .is_some_and(|(l, r)| prefix(l, r))
            {
                return true;
            }
        }
    }
    false
}

fn home_path(home: &Path, path: PathBuf) -> PathBuf {
    if let Some(base) = directories::BaseDirs::new() {
        if let Ok(relative) = path.strip_prefix(base.home_dir()) {
            return home.join(relative);
        }
    }
    path
}

// Consider the union rather than relying on workspace trust or precedence.
fn gemini_settings(home: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut paths = BTreeSet::from([
        agent_paths::gemini_cli_system_settings_path(),
        agent_paths::gemini_cli_system_defaults_path(),
        home.join(".gemini/settings.json"),
    ]);
    for parent in std::env::current_dir()?.ancestors() {
        paths.insert(parent.join(".gemini/settings.json"));
        if parent == home {
            break;
        }
    }
    Ok(paths)
}

fn check_descendants(name: &str, targets: &[Target]) -> Result<()> {
    let cwd = std::env::current_dir()?;
    for target in targets.iter().filter(|t| t.agent != "gemini") {
        if overlaps(&cwd, &target.path) {
            let filename = Path::new(name).file_name().context("Missing context filename")?;
            ensure!(
                !target.path.file_name().is_some_and(|n| same_component(n, filename)),
                "Sync target is a possible Gemini workspace descendant"
            );
        }
    }
    Ok(())
}

fn gemini_readers(
    home: &Path,
    settings: &BTreeSet<PathBuf>,
    targets: &[Target],
) -> Result<BTreeSet<PathBuf>> {
    let mut readers = BTreeSet::new();
    check_descendants("GEMINI.md", targets)?;
    for file in settings {
        if metadata(file)?.is_none() {
            continue;
        }
        let mut json = String::from_utf8(bounded(open_regular(&file.canonicalize()?)?)?)?;
        json_strip_comments::strip_comments_in_place(&mut json)
            .context("Invalid Gemini settings")?;
        let value: serde_json::Value =
            serde_json::from_str(&json).map_err(|_| anyhow::anyhow!("Invalid Gemini settings"))?;
        for dirs in [value.pointer("/context/includeDirectories"), value.get("includeDirectories")]
            .into_iter()
            .flatten()
        {
            ensure!(
                dirs.as_array().is_some_and(Vec::is_empty),
                "Cannot isolate additional Gemini context roots"
            );
        }
        for setting in [value.pointer("/context/fileName"), value.get("contextFileName")]
            .into_iter()
            .flatten()
        {
            let names =
                setting.as_array().map_or_else(|| std::slice::from_ref(setting), Vec::as_slice);
            for entry in names {
                let name = entry.as_str().context("Invalid Gemini context filename")?;
                ensure!(
                    !name.is_empty()
                        && !name.contains('$')
                        && Path::new(name).components().all(|c| matches!(c, Component::Normal(_))),
                    "Unsafe Gemini context filename"
                );
                check_descendants(name, targets)?;
                if !matches!(name, "GEMINI.md" | "AGENTS.md") {
                    readers.insert(home.join(".gemini").join(name));
                }
            }
        }
    }
    Ok(readers)
}

fn opencode_settings(home: &Path) -> Result<BTreeSet<PathBuf>> {
    let cwd = std::env::current_dir()?;
    let mut dirs = vec![
        agent_paths::opencode_config_dir(home),
        agent_dir(home, "XDG_CONFIG_HOME", ".config").join("opencode"),
        home.join(".opencode"),
        agent_dir(
            Path::new("/"),
            "CLAUDIUS_OPENCODE_SYSTEM_DIR",
            if cfg!(target_os = "macos") {
                "Library/Application Support/opencode"
            } else {
                "etc/opencode"
            },
        ),
    ];
    for parent in cwd.ancestors() {
        dirs.extend([parent.to_path_buf(), parent.join(".opencode")]);
    }
    let mut paths = BTreeSet::new();
    for dir in dirs {
        for file in ["opencode.json", "opencode.jsonc", "config.json"] {
            if file != "config.json" || dir.ends_with("opencode") {
                paths.insert(dir.join(file));
            }
        }
    }
    if let Some(file) = std::env::var_os("OPENCODE_CONFIG").filter(|v| !v.is_empty()) {
        paths.insert(cwd.join(file));
    }
    Ok(paths)
}

fn opencode_substitutions<'a>(
    value: &'a serde_json::Value,
    names: &mut Vec<&'a str>,
) -> Result<()> {
    match value {
        serde_json::Value::String(text) => {
            for tail in text.split("{file:").skip(1) {
                let (file, _) = tail.split_once('}').context("Invalid file substitution")?;
                ensure!(!file.trim().is_empty(), "Empty file substitution");
                ensure!(!file.contains("://"), "Expected a local OpenCode file substitution");
                names.push(file.trim());
            }
        },
        serde_json::Value::Array(items) => {
            for item in items {
                opencode_substitutions(item, names)?;
            }
        },
        serde_json::Value::Object(entries) => {
            for item in entries.values() {
                opencode_substitutions(item, names)?;
            }
        },
        _ => {},
    }
    Ok(())
}

// json-strip-comments 3.1.3 replaces commas before closing brackets
// and braces, including when a comment follows the comma. Keep parser
// diagnostics private because configuration strings can contain credentials.
fn parse_opencode_jsonc(mut json: String) -> Result<serde_json::Value> {
    json_strip_comments::strip_comments_in_place(&mut json)
        .map_err(|_| anyhow::anyhow!("Invalid OpenCode settings"))?;
    serde_json::from_str(&json).map_err(|_| anyhow::anyhow!("Invalid OpenCode settings"))
}

fn check_instructions(
    home: &Path,
    base: &Path,
    json: String,
    targets: &[PathBuf],
    imports: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let value = parse_opencode_jsonc(json)?;
    let mut names = Vec::new();
    opencode_substitutions(&value, &mut names)?;
    if let Some(list) = value.get("instructions") {
        for item in list.as_array().context("Expected OpenCode instructions array")? {
            names.push(item.as_str().context("Invalid OpenCode instruction")?);
        }
    }
    for name in names {
        if name.starts_with("https://") || name.starts_with("http://") {
            continue;
        }
        // A wildcard can select a symlink or a file created by this sync.
        // Refuse unbounded readers instead of expanding only today's matches.
        ensure!(
            !name.contains(['*', '?', '[', '{', '$', '!', '\\', '(']),
            "Cannot isolate OpenCode instruction pattern"
        );
        let cwd = std::env::current_dir()?;
        let mut paths = Vec::new();
        if let Some(rest) = name.strip_prefix("~/") {
            paths.push(home.join(rest));
        } else {
            paths.push(base.join(name));
            if base.starts_with(&cwd) {
                paths.extend(base.ancestors().take_while(|p| *p != cwd).map(|dir| dir.join(name)));
            }
            paths.extend(cwd.ancestors().map(|dir| dir.join(name)));
        }
        for path in paths {
            let resolved = resolve_reader(&path, &mut 40)?;
            imports.insert(path.clone());
            for target in targets {
                ensure!(
                    !overlaps(&resolved, target) && !overlaps(&path, target),
                    "OpenCode instructions overlap another agent"
                );
            }
        }
    }
    Ok(())
}

fn check_opencode(
    home: &Path,
    targets: &[PathBuf],
    files: &BTreeSet<PathBuf>,
    imports: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    for file in files {
        if metadata(file)?.is_none() {
            continue;
        }
        let json = String::from_utf8(bounded(open_regular(&file.canonicalize()?)?)?)?;
        check_instructions(
            home,
            file.parent().context("Invalid config path")?,
            json,
            targets,
            imports,
        )?;
    }
    if let Some(json) =
        std::env::var("OPENCODE_CONFIG_CONTENT").ok().filter(|s| !s.trim().is_empty())
    {
        check_instructions(home, &std::env::current_dir()?, json, targets, imports)?;
    }
    Ok(())
}

const WORKSPACE_NAMES: [&str; 5] =
    ["AGENTS.md", "AGENTS.override.md", "CLAUDE.md", "CLAUDE.local.md", "GEMINI.md"];

#[derive(Default)]
struct Workspace {
    dirs: Vec<PathBuf>,
    rules: BTreeSet<PathBuf>,
    gemini: BTreeSet<PathBuf>,
    codex: BTreeSet<PathBuf>,
    opencode: BTreeSet<PathBuf>,
    remaining: usize,
}

fn discover_workspace(home: &Path, root: &Path, targets: &[Target]) -> Result<Workspace> {
    let mut scan = Workspace {
        gemini: gemini_settings(home)?,
        opencode: opencode_settings(home)?,
        remaining: 1_000_000,
        ..Workspace::default()
    };
    let cwd = std::env::current_dir()?;
    if metadata(&root.join("rules.private"))?.is_none()
        && !targets.iter().any(|t| overlaps(&cwd, &t.path))
    {
        return Ok(scan);
    }
    let mut dirs = vec![cwd];
    while let Some(dir) = dirs.pop() {
        let in_rules = dir.ancestors().any(|p| has_suffix(p, ".claude/rules"));
        for item in fs::read_dir(&dir)? {
            scan.remaining =
                scan.remaining.checked_sub(1).context("Workspace scan limit exceeded")?;
            let entry = item?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                dirs.push(entry.path());
                continue;
            }
            let path = entry.path();
            if kind.is_symlink() {
                let resolved = resolve_reader(&path, &mut 40)?;
                ensure!(
                    !targets.iter().any(|t| overlaps(&resolved, &t.path))
                        && !metadata(&resolved)?.is_some_and(|meta| meta.is_dir()),
                    "Cannot isolate linked workspace directory or target"
                );
            }
            scan.record_settings(&path)?;
            if in_rules && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md")) {
                scan.rules.insert(path);
                ensure!(scan.rules.len() <= 512, "Too many workspace instructions");
            }
        }
        scan.dirs.push(dir);
    }
    Ok(scan)
}

fn has_suffix(path: &Path, tail: &str) -> bool {
    let mut parts = path.components().rev();
    Path::new(tail)
        .components()
        .rev()
        .all(|p| parts.next().is_some_and(|c| same_component(c.as_os_str(), p.as_os_str())))
}

impl Workspace {
    fn record_settings(&mut self, path: &Path) -> Result<()> {
        if has_suffix(path, ".codex/config.toml") {
            self.codex.insert(path.to_owned());
        } else if has_suffix(path, ".gemini/settings.json") {
            self.gemini.insert(path.to_owned());
        } else if has_suffix(path, "opencode.json") || has_suffix(path, "opencode.jsonc") {
            self.opencode.insert(path.to_owned());
        }
        ensure!(
            self.codex
                .len()
                .saturating_add(self.gemini.len())
                .saturating_add(self.opencode.len())
                <= 512,
            "Too many workspace settings"
        );
        Ok(())
    }
}

fn workspace_files(
    policy: &DocPolicy,
    home: &Path,
    scan: &Workspace,
    extra: &BTreeSet<PathBuf>,
    settings: &mut BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>> {
    let mut paths = scan.rules.clone();
    let mut names = WORKSPACE_NAMES.map(PathBuf::from).to_vec();
    names.push(PathBuf::from(".claude/CLAUDE.md"));
    names.extend(policy.fallback.iter().cloned());
    for file in extra {
        names.push(file.strip_prefix(home.join(".gemini"))?.to_owned());
    }
    let mut remaining = scan.remaining;
    for dir in &scan.dirs {
        for name in &names {
            remaining = remaining.checked_sub(1).context("Workspace scan limit exceeded")?;
            let path = dir.join(name);
            if metadata(&path)?.is_some() {
                paths.insert(path);
                ensure!(paths.len() <= 512, "Too many workspace instructions");
            }
        }
    }
    let global = home.join(".gemini");
    for parent in std::env::current_dir()?.ancestors() {
        for name in WORKSPACE_NAMES {
            paths.insert(parent.join(name));
        }
        for name in [
            ".mcp.json",
            ".agents/mcp_config.json",
            ".codex/config.toml",
            ".claude/settings.json",
            ".claude/settings.local.json",
        ] {
            settings.insert(parent.join(name));
        }
        for file in extra {
            paths.insert(parent.join(file.strip_prefix(&global)?));
        }
        if parent == home {
            break;
        }
        paths.insert(parent.join(".claude/CLAUDE.md"));
    }
    Ok(paths)
}

fn default_opencode(home: &Path) -> PathBuf {
    agent_dir(home, "XDG_CONFIG_HOME", ".config").join("opencode/AGENTS.md")
}

#[derive(Default)]
struct DocPolicy {
    limit: Option<usize>,
    profile_limit: Option<usize>,
    fallback: BTreeSet<PathBuf>,
}

impl DocPolicy {
    fn include(&mut self, table: &toml::Table, profile: bool) -> Result<()> {
        if let Some(setting) = table.get("project_doc_max_bytes") {
            let size =
                usize::try_from(setting.as_integer().context("Invalid Codex instruction budget")?)?;
            let limit = if profile { &mut self.profile_limit } else { &mut self.limit };
            *limit = Some(limit.map_or(size, |v| v.min(size)));
        }
        if let Some(setting) = table.get("project_doc_fallback_filenames") {
            for entry in setting.as_array().context("Invalid fallback names")? {
                let name = Path::new(entry.as_str().context("Invalid fallback name")?);
                ensure!(name.file_name() == Some(name.as_os_str()), "Expected a fallback filename");
                self.fallback.insert(name.to_path_buf());
            }
        }
        Ok(())
    }
}

fn named_profile(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().ends_with(".config.toml"))
}

fn codex_paths(
    home: &Path,
    policy: &mut DocPolicy,
    settings: &mut BTreeSet<PathBuf>,
    descendants: &BTreeSet<PathBuf>,
) -> Result<Vec<(&'static str, PathBuf)>> {
    let mut files = BTreeSet::from([
        home.join(".codex/config.toml"),
        agent_dir(home, "CODEX_HOME", ".codex").join("config.toml"),
        agent_dir(Path::new("/"), "CLAUDIUS_CODEX_SYSTEM_CONFIG_PATH", "etc/codex/config.toml"),
        agent_paths::codex_managed_config_path(),
        agent_paths::codex_requirements_path(),
    ]);
    let cwd = std::env::current_dir()?;
    for parent in cwd.ancestors() {
        files.insert(parent.join(".codex/config.toml"));
        if parent == home {
            break;
        }
    }
    files.extend(descendants.iter().cloned());
    for dir in BTreeSet::from([home.join(".codex"), agent_dir(home, "CODEX_HOME", ".codex")]) {
        if metadata(&dir)?.is_some() {
            for item in fs::read_dir(dir)? {
                let path = item?.path();
                if named_profile(&path) {
                    files.insert(path);
                    ensure!(files.len() <= 512, "Too many Codex layers");
                }
            }
        }
    }
    let mut readers = vec![
        ("codex", home.join(".codex/AGENTS.md")),
        ("codex", home.join(".codex/AGENTS.override.md")),
        ("opencode", default_opencode(home)),
    ];
    for file in files {
        settings.insert(file.clone());
        if metadata(&file)?.is_none() {
            continue;
        }
        read_codex_layer(&file, home, &cwd, &mut readers, policy)?;
    }
    for parent in cwd.ancestors() {
        readers.extend(policy.fallback.iter().map(|name| ("workspace", parent.join(name))));
    }
    Ok(readers)
}

fn read_codex_layer(
    file: &Path,
    home: &Path,
    cwd: &Path,
    readers: &mut Vec<(&'static str, PathBuf)>,
    policy: &mut DocPolicy,
) -> Result<()> {
    let contents = String::from_utf8(bounded(open_regular(&file.canonicalize()?)?)?)?;
    let value: toml::Table =
        toml::from_str(&contents).map_err(|_| anyhow::anyhow!("Invalid Codex configuration"))?;
    let base = file.parent().context("Missing Codex configuration directory")?;
    let project = base.parent().filter(|p| p.starts_with(cwd));
    let optional = named_profile(file) || project.is_some_and(|p| p != cwd);
    for (idx, table) in std::iter::once(&value)
        .chain(
            value
                .get("profiles")
                .and_then(toml::Value::as_table)
                .into_iter()
                .flat_map(|profiles| profiles.values().filter_map(toml::Value::as_table)),
        )
        .enumerate()
    {
        policy.include(table, idx != 0 || optional)?;
        for key in ["model_instructions_file", "experimental_instructions_file"] {
            if let Some(setting) = table.get(key) {
                let name = setting.as_str().context("Invalid Codex instruction filename")?;
                ensure!(
                    !name.is_empty() && !name.contains('$'),
                    "Unsupported Codex instruction filename"
                );
                if let Some(rest) = name.strip_prefix("~/") {
                    readers.push(("codex", home.join(rest)));
                } else {
                    readers.push(("codex", base.join(name)));
                    readers.push(("codex", cwd.join(name)));
                    readers.extend(project.map(|dir| ("codex", dir.join(name))));
                }
            }
        }
    }
    Ok(())
}

fn global_readers(home: &Path) -> [(&'static str, PathBuf); 9] {
    [
        ("codex", agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.override.md")),
        ("codex", agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.md")),
        ("opencode", agent_paths::opencode_config_dir(home).join("AGENTS.md")),
        ("gemini", home.join(".gemini/AGENTS.md")),
        ("gemini", home.join(".gemini/GEMINI.md")),
        ("antigravity", agent_paths::antigravity_shared_config_dir(home).join("AGENTS.md")),
        ("antigravity", home.join(".gemini/config/GEMINI.md")),
        ("claude-code", agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("CLAUDE.md")),
        ("claude-code", home.join(".claude/CLAUDE.md")),
    ]
}

fn claude_rules(
    home: &Path,
    settings: &mut BTreeSet<PathBuf>,
) -> Result<Vec<(&'static str, PathBuf)>> {
    let mut dirs = BTreeSet::from([
        home.join(".claude/rules"),
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("rules"),
        agent_paths::claude_code_managed_dir().join("rules"),
    ]);
    for parent in std::env::current_dir()?.ancestors() {
        dirs.insert(parent.join(".claude/rules"));
        if parent == home {
            break;
        }
    }
    let mut seen = BTreeSet::new();
    let mut readers = Vec::new();
    while let Some(dir) = dirs.pop_first() {
        settings.insert(dir.clone());
        let resolved = resolve_reader(&dir, &mut 40)?;
        if !seen.insert(resolved.clone()) || metadata(&resolved)?.is_none() {
            continue;
        }
        ensure!(seen.len() <= 512, "Too many Claude rule directories");
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let dest = resolve_reader(&path, &mut 40)?;
            if metadata(&dest)?.is_some_and(|m| m.is_dir()) {
                dirs.insert(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
                readers.push(("workspace", path));
            } else if metadata(&path)?.is_some_and(|m| m.is_symlink()) {
                settings.insert(path);
            }
        }
    }
    Ok(readers)
}

fn distinct_targets(targets: &[Target]) -> Result<()> {
    for (index, target) in targets.iter().enumerate() {
        ensure!(
            !targets.iter().take(index).any(|prev| overlaps(&prev.path, &target.path)),
            "Overlapping instruction targets"
        );
    }
    Ok(())
}

fn check_paths(
    home: &Path,
    root: &Path,
    targets: &[Target],
    common: &str,
    policy: &mut DocPolicy,
) -> Result<(BTreeSet<PathBuf>, Vec<PathBuf>)> {
    distinct_targets(targets)?;
    let scan = discover_workspace(home, root, targets)?;
    let mut settings = scan.gemini.clone();
    let extra = gemini_readers(home, &settings, targets).context("Inspecting Gemini settings")?;
    if targets.iter().any(|t| matches!(t.agent, "gemini" | "antigravity")) {
        for file in &extra {
            ensure!(!has_block(file)?, "Reconcile additional Gemini context");
            check_dedicated(file, common)?;
        }
    }
    let codex = codex_paths(home, policy, &mut settings, &scan.codex)?;
    let workspace = workspace_files(policy, home, &scan, &extra, &mut settings)?;
    let mut imports = BTreeSet::new();
    let mut protected = BTreeSet::from([root.join("rules.private")]);
    let mut foreign = protected.clone();
    for (reader, file) in global_readers(home)
        .into_iter()
        .chain(codex)
        .chain(claude_rules(home, &mut settings)?)
        .chain([("workspace", agent_paths::claude_code_managed_dir().join("CLAUDE.md"))])
        .chain(workspace.into_iter().map(|p| ("workspace", p)))
        .chain(extra.into_iter().map(|path| ("gemini", path)))
    {
        let resolved = resolve_reader(&file, &mut 40)?;
        ensure!(
            !overlaps(&resolved, &root.join("rules.private")),
            "Reader overlaps private sources"
        );
        imports.insert(file.clone());
        if reader != "workspace" {
            protected.extend([file.clone(), resolved.clone()]);
            if reader != "opencode" {
                foreign.extend([file.clone(), resolved.clone()]);
            }
        }
        for target in targets {
            if reader != target.agent {
                ensure!(
                    !overlaps(&resolved, &target.path) && !overlaps(&file, &target.path),
                    "Instruction path overlaps {reader}"
                );
            }
        }
    }
    settings.insert(agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("AGENTS.md"));
    let files = scan.opencode;
    let destinations = protected.into_iter().collect::<Vec<_>>();
    check_opencode(home, &foreign.into_iter().collect::<Vec<_>>(), &files, &mut imports)?;
    check_sources(home, root, targets, settings.into_iter().chain(files).collect())?;
    Ok((imports, destinations))
}

// Follow both existing files and pending replacements, including indirect
// references. Check each edge before deduplication, even for missing files.
fn check_imports(
    home: &Path,
    mut pending: BTreeSet<PathBuf>,
    targets: &[PathBuf],
    changes: &[Change],
) -> Result<()> {
    let mut visited = BTreeSet::new();
    while let Some(path) = pending.pop_first() {
        let resolved = resolve_reader(&path, &mut 40)?;
        let parent = resolve_reader(path.parent().context("Invalid import origin")?, &mut 40)?;
        if !visited.insert((resolved.clone(), parent)) {
            continue;
        }
        ensure!(visited.len() <= 512, "Too many context imports");
        let mut bodies = Vec::new();
        if metadata(&resolved)?.is_some_and(|m| m.is_file()) {
            let file = open_regular(&resolved)?;
            ensure!(
                file.metadata()?.nlink() == 1 || resolved.starts_with("/nix/store"),
                "Unsafe import link count"
            );
            bodies.push(bounded(file)?);
        }
        for change in changes.iter().filter(|c| c.target.path == resolved) {
            bodies.push(change.next.bytes.clone());
        }
        for bytes in bodies {
            let body = String::from_utf8_lossy(&bytes);
            for origin in [&path, &resolved] {
                let base = origin.parent().context("Invalid import origin")?;
                collect_imports(&body, base, home, targets, &mut pending)
                    .with_context(|| format!("Checking imports in {}", origin.display()))?;
            }
        }
    }
    Ok(())
}

fn collect_imports(
    body: &str,
    base: &Path,
    home: &Path,
    targets: &[PathBuf],
    pending: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let tokens = body.split_whitespace().chain(body.split([' ', '\t', '\r', '\n']));
    for raw in tokens.filter_map(|token| {
        token
            .trim_start_matches(['"', '\'', '<', '(', '[', '\x60', '*'])
            .strip_prefix('@')
    }) {
        let trimmed = raw
            .trim_matches(['"', '\'', '<', '>', '(', ')', '[', ']', '\x60', ',', ';', ':'])
            .trim_end_matches('.');
        for name in BTreeSet::from([raw, trimmed]) {
            if name.is_empty() {
                continue;
            }
            ensure!(
                !name.contains(['*', '?', '{', '$', '\\']),
                "Dynamic context import cannot be isolated"
            );
            let file =
                name.strip_prefix("~/").map_or_else(|| base.join(name), |rest| home.join(rest));
            let resolved = resolve_reader(&file, &mut 40)?;
            for target in targets {
                ensure!(
                    !overlaps(&resolved, target) && !overlaps(&file, target),
                    "Context import overlaps a sync target"
                );
            }
            ensure!(
                resolved.starts_with(home) || resolved.starts_with(resolve_reader(base, &mut 40)?),
                "External context import cannot be verified"
            );
            if metadata(&resolved)?.is_some_and(|m| m.is_file()) {
                pending.insert(file);
            }
        }
    }
    Ok(())
}

fn check_sources(
    home: &Path,
    root: &Path,
    targets: &[Target],
    settings: BTreeSet<PathBuf>,
) -> Result<()> {
    let desktop = directories::BaseDirs::new()
        .context("Missing config directory")?
        .config_dir()
        .join("Claude/claude_desktop_config.json");
    let mut inputs = settings;
    for entry in fs::read_dir(root)? {
        let file = entry?.path();
        if file
            .extension()
            .is_some_and(|ext| ext == "json" || ext == "toml" || ext == "jsonc")
        {
            inputs.insert(file);
        }
    }
    for source in [
        desktop,
        home.join(".codex/config.toml"),
        home.join(".gemini/antigravity/mcp_config.json"),
        root.join("rules"),
        root.join("rules.private"),
        root.join("global_context.toml"),
        crate::app_config::AppConfig::config_path()?,
        home.join(".claude.json"),
        home.join(".claude/settings.json"),
        home.join(".claude/settings.local.json"),
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join(".claude.json"),
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("settings.local.json"),
        agent_paths::claude_code_managed_settings_path(),
        agent_paths::claude_code_managed_mcp_path(),
        agent_paths::codex_requirements_path(),
        agent_paths::codex_managed_config_path(),
        agent_paths::antigravity_shared_config_dir(home).join("mcp_config.json"),
        agent_paths::antigravity_cli_dir(home).join("settings.json"),
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("settings.json"),
        agent_dir(home, "CODEX_HOME", ".codex").join("config.toml"),
    ]
    .into_iter()
    .chain(inputs)
    {
        let resolved = resolve_reader(&source, &mut 40)?;
        for target in targets {
            ensure!(
                !overlaps(&resolved, &target.path) && !overlaps(&source, &target.path),
                "Instruction path overlaps rule sources or configuration or workspace files"
            );
        }
    }
    Ok(())
}
#[derive(PartialEq, Eq)]
struct Snapshot {
    bytes: Vec<u8>,
    mode: u32,
    owner: Option<(u32, u32)>,
    label: Option<Vec<u8>>,
}

fn check_access(file: &fs::File, path: &Path) -> Result<Option<Vec<u8>>> {
    #[cfg(not(target_os = "macos"))]
    let _ = path;
    #[cfg(target_os = "macos")]
    {
        let result = std::process::Command::new("/bin/ls").args(["-lde"]).arg(path).output()?;
        ensure!(
            result.status.success()
                && result.stdout.get(10) != Some(&b'+')
                && result.stdout.split_inclusive(|b| *b == b'\n').count() == 1,
            "Cannot preserve macOS ACL"
        );
    }
    let size = rustix::fs::flistxattr_query(file).context("Cannot inspect access metadata")?;
    if size > 0 {
        let mut names = vec![0; size];
        let len = rustix::fs::flistxattr(file, names.as_mut_slice())?;
        ensure!(
            names.get(..len) == Some(b"security.selinux\0".as_slice()),
            "Cannot preserve extended attributes or ACLs"
        );
        let mut label = vec![0; rustix::fs::fgetxattr_query(file, "security.selinux")?];
        let size_read = rustix::fs::fgetxattr(file, "security.selinux", label.as_mut_slice())?;
        label.truncate(size_read);
        return Ok(Some(label));
    }
    Ok(None)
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
    let file = open_regular(path)?;
    let opened = file.metadata()?;
    ensure!(
        (meta.dev(), meta.ino()) == (opened.dev(), opened.ino()),
        "Target changed during inspection"
    );
    inspect(file, path).map(Some)
}

fn inspect(file: fs::File, path: &Path) -> Result<Snapshot> {
    let opened = file.metadata()?;
    ensure!(
        opened.is_file() && opened.nlink() == 1 && opened.mode() & 0o7000 == 0,
        "Unsafe target file"
    );
    let label = check_access(&file, path)?;
    let bytes = bounded(file)?;
    Ok(Snapshot {
        bytes,
        mode: opened.mode() & 0o777,
        label,
        owner: Some((opened.uid(), opened.gid())),
    })
}

// Discovery does not replace the file. Check the open inode and read
// bounded content without imposing replacement metadata requirements.
fn discovery_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(meta) = metadata(path)? else { return Ok(None) };
    ensure!(meta.is_file(), "Unsafe discovery file");
    let file = open_regular(path)?;
    let opened = file.metadata()?;
    ensure!(
        opened.nlink() == 1 && (opened.dev(), opened.ino()) == (meta.dev(), meta.ino()),
        "Unsafe discovery link"
    );
    bounded(file).map(Some)
}

fn has_block(path: &Path) -> Result<bool> {
    discovery_bytes(path)?.map_or(Ok(false), |old| Ok(bounds(&old)?.is_some()))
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
    if start.is_some() {
        // A literal example in a code block is user content. Both markers
        // must parse as independent HTML comments in the original document.
        let markdown = String::from_utf8_lossy(bytes);
        ensure!(
            standalone_markers(&markdown),
            "Context markers must be standalone Markdown comments"
        );
    }
    Ok(start.zip(end))
}

fn standalone_markers(markdown: &str) -> bool {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut block = String::new();
    let mut markers = Vec::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::HtmlBlock) => block.clear(),
            Event::Html(text) => block.push_str(&text),
            Event::End(TagEnd::HtmlBlock) => match block.trim() {
                START => markers.push(START),
                END => markers.push(END),
                _ => {},
            },
            _ => {},
        }
    }
    markers == [START, END]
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
            Event::SoftBreak | Event::HardBreak => {
                if let Some(title) = &mut current {
                    title.push(' ');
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
    let Some(old) = discovery_bytes(path)? else { return Ok(()) };
    if let Some((start, end)) = bounds(&old)? {
        check_unmanaged(&old, start, end, common)?;
        let managed = old.get(start..end).context("Invalid managed range")?;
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
        check_headings(&old, common)?;
    }
    Ok(())
}

fn merge(old: &[u8], body: &str) -> Result<Vec<u8>> {
    let block = format!("{START}\n{body}\n\n{END}");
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
        let merged = [prefix, block.as_bytes(), suffix].concat();
        bounds(&merged)?;
        return Ok(merged);
    }
    check_headings(old, body)?;
    let mut bytes = old.to_vec();
    if !old.is_empty() && !old.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    if !bytes.is_empty() && !bytes.ends_with(b"\n\n") {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(block.as_bytes());
    bytes.push(b'\n');
    bounds(&bytes)?;
    Ok(bytes)
}

struct Change {
    target: Target,
    old: Option<Snapshot>,
    next: Snapshot,
}

fn check_claude_fallback(home: &Path, target: &Target, common: &[String]) -> Result<()> {
    {
        let guard = target.path.with_file_name("AGENTS.md");
        ensure!(
            discovery_bytes(&guard)?.is_some_and(|s| std::str::from_utf8(&s)
                .is_ok_and(|text| text.trim() == "Use shared instructions only."
                    || common.first().is_some_and(|public| text.trim() == public.trim()))),
            "Create a shared AGENTS.md beside CLAUDE.md to prevent local OpenCode fallback"
        );
    }
    if overlaps(&target.path, &resolve_reader(&home.join(".claude/CLAUDE.md"), &mut 40)?) {
        for native in BTreeSet::from([
            agent_paths::opencode_config_dir(home).join("AGENTS.md"),
            default_opencode(home),
        ]) {
            ensure!(discovery_bytes(&home_path(home,native))?.is_some_and(|s|!s.iter().all(u8::is_ascii_whitespace)),
              "Create native OpenCode instructions for both active and default profiles before syncing Claude private rules");
        }
    }
    Ok(())
}

fn plan(
    home: &Path,
    root: &Path,
    target: Target,
    common: &[String],
    limit: usize,
) -> Result<Option<Change>> {
    let old = snapshot(&target.path)?;
    let bytes = old.as_ref().map_or(&[][..], |s| s.bytes.as_slice());
    let mode = old.as_ref().map_or(0o600, |s| s.mode);
    let mut private = private_rules(root, target.agent)?;
    if !private.is_empty() || (target.common && common.len() > 1) {
        ensure!(
            !overlaps(&std::env::current_dir()?, &target.path),
            "Cannot isolate scoped private rules below the current working directory"
        );
    }
    if target.agent == "claude-code" && !private.is_empty() {
        check_claude_fallback(home, &target, common)?;
    }
    if target.agent == "gemini" {
        ensure!(
            private.is_empty(),
            "Gemini instructions are also visible to Antigravity; cannot isolate private rules"
        );
    }
    let mut pieces = Vec::new();
    if target.common {
        pieces.extend_from_slice(common);
    }
    if !private.is_empty() || pieces.len() > 1 {
        ensure!(mode == 0o600, "Private instructions require mode 0600");
    }
    pieces.append(&mut private);
    if pieces.is_empty() && bounds(bytes)?.is_none() {
        return Ok(None);
    }
    let merged = merge(bytes, &join_rules(&pieces)?)?;
    ensure!(merged.len() <= MAX_BYTES, "Context import too large");
    ensure!(
        target.agent != "codex" || merged.len() <= limit,
        "Codex instruction budget exceeded ({limit} bytes)"
    );
    let next = Snapshot {
        bytes: merged,
        mode,
        label: old.as_ref().and_then(|s| s.label.clone()),
        owner: old.as_ref().and_then(|s| s.owner),
    };
    Ok((old.as_ref() != Some(&next)).then_some(Change { target, old, next }))
}

// Bind every mutation to the directory opened without following links.
fn pin(path: &Path, create: bool) -> Result<fs::File> {
    use rustix::fs::{mkdirat, openat, Mode, OFlags};
    let mut dir = fs::File::open("/")?;
    ensure!(path.is_absolute(), "Expected absolute directory");
    let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    for component in path.components().skip(1) {
        let Component::Normal(name) = component else { bail!("Unsafe directory component") };
        dir = match openat(&dir, name, flags, Mode::empty()) {
            Err(rustix::io::Errno::NOENT) if create => {
                match mkdirat(&dir, name, Mode::RWXU) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {},
                    Err(e) => return Err(e.into()),
                }
                openat(&dir, name, flags, Mode::empty())?
            },
            other => other?,
        }
        .into();
    }
    Ok(dir)
}

fn copy_at(
    dir: &fs::File,
    path: &Path,
    suffix: &str,
    content: &Snapshot,
    mode: u32,
    retained: &mut Vec<PathBuf>,
) -> Result<(PathBuf, Snapshot)> {
    use rustix::fs::{openat, Mode, OFlags};
    let name = PathBuf::from(format!(".claudius-context-{:032x}.{suffix}", fastrand::u128(..)));
    let mut file: fs::File = openat(
        dir,
        &name,
        OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDWR,
        Mode::RUSR | Mode::WUSR,
    )?
    .into();
    let local = path.with_file_name(&name);
    retained.push(local.clone());
    let label = check_access(&file, &local)?;
    if let Some(owner) = content.owner {
        ensure!(label == content.label, "Cannot preserve SELinux label");
        let meta = file.metadata()?;
        ensure!(owner == (meta.uid(), meta.gid()), "Cannot preserve target ownership");
    }
    let original = file.metadata()?;
    file.write_all(&content.bytes)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.sync_all()?;
    let expected = Snapshot {
        bytes: content.bytes.clone(),
        mode,
        owner: Some((original.uid(), original.gid())),
        label,
    };
    ensure!(
        read_at(dir, path, &name)?.as_ref() == Some(&expected),
        "Copy differs from planned bytes or metadata"
    );
    Ok((name, expected))
}

struct Pending<'a> {
    change: &'a Change,
    dir: fs::File,
    name: &'a Path,
    saved: PathBuf,
    installed: Snapshot,
}

fn read_at(dir: &fs::File, path: &Path, name: &Path) -> Result<Option<Snapshot>> {
    use rustix::fs::{openat, Mode, OFlags};
    let file: fs::File = match openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        result => result?.into(),
    };
    inspect(file, &path.with_file_name(name)).map(Some)
}

impl<'a> Pending<'a> {
    fn stage(change: &'a Change, backup: bool, retained: &mut Vec<PathBuf>) -> Result<Self> {
        let path = &change.target.path;
        let dir = pin(path.parent().context("Missing parent")?, true)?;
        let name = Path::new(path.file_name().context("Missing filename")?);
        let (saved, installed) =
            copy_at(&dir, path, "recovery", &change.next, change.next.mode, retained)?;
        let pending = Self { change, dir, name, saved, installed };
        pending.check_route()?;
        if let Some(old) = change.old.as_ref().filter(|_| backup) {
            copy_at(&pending.dir, path, "bak", old, 0o600, retained)?;
        }
        Ok(pending)
    }

    fn check_route(&self) -> Result<()> {
        let parent = self.change.target.path.parent().context("Missing parent")?;
        let actual = pin(parent, false)?.metadata()?;
        let original = self.dir.metadata()?;
        ensure!(
            (actual.dev(), actual.ino()) == (original.dev(), original.ino()),
            "Target directory changed"
        );
        Ok(())
    }

    fn matches(&self, name: &Path, expected: Option<&Snapshot>) -> bool {
        read_at(&self.dir, &self.change.target.path, name).is_ok_and(|v| v.as_ref() == expected)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        use rustix::fs::{renameat_with, RenameFlags};
        let flags = if self.change.old.is_some() {
            RenameFlags::EXCHANGE
        } else {
            RenameFlags::NOREPLACE
        };
        renameat_with(&self.dir, from, &self.dir, to, flags)?;
        Ok(())
    }

    fn recovery(&self) -> PathBuf {
        self.change.target.path.with_file_name(&self.saved)
    }

    fn publish(&self) -> Result<()> {
        self.check_route()?;
        ensure!(self.matches(self.name, self.change.old.as_ref()), "Target changed during sync");
        ensure!(self.matches(&self.saved, Some(&self.installed)), "Staged content changed");
        self.rename(&self.saved, self.name)?;
        self.verify_installed()
    }

    fn verify_installed(&self) -> Result<()> {
        ensure!(
            self.matches(self.name, Some(&self.installed)),
            "Installed content or access metadata changed, inspect target and recovery path"
        );
        // Never unlink displaced files: an editor can still hold the inode.
        if self.check_route().is_err() || !self.matches(&self.saved, self.change.old.as_ref()) {
            self.restore().context("Replacement installed, automatic recovery failed")?;
            bail!("Directory or content changed during exchange, restored displaced entry");
        }
        Ok(())
    }

    fn restore(&self) -> Result<()> {
        ensure!(
            self.matches(self.name, Some(&self.installed)),
            "Concurrent modification during rollback"
        );
        self.rename(self.name, &self.saved)?;
        if !self.matches(&self.saved, Some(&self.installed)) {
            self.rename(&self.saved, self.name)?;
            bail!("Concurrent edit restored during rollback");
        }
        Ok(())
    }
}

fn apply(changes: &[Change], backup: bool) -> Result<Vec<PathBuf>> {
    let mut retained = Vec::new();
    let result = apply_inner(changes, backup, &mut retained);
    result.with_context(|| {
        format!(
            "Inspect staging and backup paths: {}",
            retained.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        )
    })
}

fn apply_inner(
    changes: &[Change],
    backup: bool,
    retained: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>> {
    let staged = changes
        .iter()
        .map(|c| Pending::stage(c, backup, retained))
        .collect::<Result<Vec<_>>>()?;
    let mut written: Vec<&Pending<'_>> = Vec::new();
    for pending in &staged {
        if let Err(error) = pending.publish() {
            let mut failures = Vec::new();
            for prev in written.iter().rev() {
                if let Err(reason) = prev.restore() {
                    failures.push(format!("{}: {reason:#}", prev.recovery().display()));
                }
            }
            let detail = if failures.is_empty() {
                "prior writes rolled back".to_owned()
            } else {
                format!("rollback failed for {}", failures.join(", "))
            };
            return Err(error).with_context(|| {
                format!(
                    "Context update failed for {}: {detail}, inspect {}",
                    pending.change.target.agent,
                    staged
                        .iter()
                        .map(|p| p.recovery().display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
        }
        written.push(pending);
    }
    Ok(staged
        .iter()
        .filter(|p| p.change.old.is_some())
        .map(Pending::recovery)
        .collect())
}

/// Results of global context synchronization.
#[derive(Debug)]
pub struct SyncReport {
    /// Agent files that changed or would change.
    pub agents: Vec<&'static str>,
    /// Displaced files retained for writers with open handles.
    pub recovery: Vec<PathBuf>,
}

/// Return agents whose global context differs, applying changes unless previewing.
///
/// # Errors
/// Returns an error on unsafe input, malformed markers or a failed write.
pub fn sync(args: &SyncContextArgs) -> Result<SyncReport> {
    ensure!(
        std::env::var_os("GEMINI_CLI_HOME").is_none_or(|v| v.is_empty()),
        "Unsupported GEMINI_CLI_HOME override"
    );
    ensure!(
        args.global
            && matches!(
                args.agent.as_str(),
                "all" | "claude" | "claude-code" | "codex" | "gemini" | "antigravity" | "opencode"
            ),
        "Expected a supported global context agent"
    );
    ensure!(!(args.check && (args.dry_run || args.backup)), "Conflicting context sync options");
    let base = directories::BaseDirs::new().context("Missing home directory")?;
    let home = base.home_dir().canonicalize()?;
    let root = Config::get_config_dir()?;
    ensure!(root.is_absolute(), "Expected absolute configuration directory");
    let root_dir = root.canonicalize()?;
    let mut common = vec![public_rules(&root_dir)?];
    common.extend(private_rules(&root_dir, "shared")?);
    let mut changes = Vec::new();
    let discovery = join_rules(&common)?;
    let mut selected = targets(&home, &args.agent, &discovery)?;
    for target in &mut selected {
        target.path = home_path(&home, target.path.clone());
    }
    let mut policy = DocPolicy::default();
    let (imports, destinations) = check_paths(&home, &root_dir, &selected, &discovery, &mut policy)
        .context("Checking paths")?;

    for target in selected {
        let agent = target.agent;
        if let Some(change) = plan(
            &home,
            &root_dir,
            target,
            &common,
            policy.limit.unwrap_or(32768).min(policy.profile_limit.unwrap_or(usize::MAX)),
        )
        .with_context(|| format!("Cannot synchronize {agent}"))?
        {
            changes.push(change);
        }
    }
    check_imports(&home, imports, &destinations, &changes)?;
    let recovery = if args.check || args.dry_run {
        Vec::new()
    } else {
        apply(&changes, args.backup)?
    };
    Ok(SyncReport { agents: changes.iter().map(|c| c.target.agent).collect(), recovery })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_unknown_library_agent_and_cumulative_overflow() {
        let args = SyncContextArgs {
            global: true,
            agent: "invalid".into(),
            check: true,
            dry_run: false,
            backup: false,
        };
        assert!(sync(&args).is_err());
        assert!(join_rules(&["a".repeat(MAX_BYTES / 2), "b".repeat(MAX_BYTES / 2)]).is_err());
    }

    #[test]
    fn failure_reports_every_staged_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join("first");
        fs::write(&path, "unchanged")?;
        if rustix::fs::flistxattr_query(fs::File::open(&path)?) == Err(rustix::io::Errno::NOTSUP) {
            ensure!(snapshot(&path).is_err());
            return Ok(());
        }
        let mut changes = Vec::new();
        for name in ["first", "last"] {
            let target = Target { agent: "codex", path: root.join(name), common: true };
            changes.push(
                plan(&root, &root, target, &["rule".to_owned()], 32768)?.context("Missing plan")?,
            );
        }
        changes.last_mut().context("Missing plan")?.next.owner = Some((u32::MAX, u32::MAX));
        let error = apply(&changes, true).expect_err("invalid owner");
        let files = fs::read_dir(&root)?.collect::<std::io::Result<Vec<_>>>()?;
        ensure!(files.len() == 4);
        for entry in files {
            if entry.path() != path {
                ensure!(error.to_string().contains(&entry.path().display().to_string()));
            }
        }
        ensure!(fs::read(path)? == b"unchanged");
        Ok(())
    }

    #[test]
    fn opencode_trailing_commas_and_sanitized_errors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let mut imports = BTreeSet::new();
        check_instructions(home, home, r#"{"instructions":[],}"#.to_owned(), &[], &mut imports)?;
        let error = check_instructions(
            home,
            home,
            r#"{"instructions": [invalid-secret]}"#.to_owned(),
            &[],
            &mut imports,
        )
        .expect_err("malformed JSONC");
        ensure!(!format!("{error:#}").contains("invalid-secret"));
        Ok(())
    }

    #[test]
    fn normalized_import_cycle_terminates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().canonicalize()?;
        fs::create_dir(home.join("alias"))?;
        let file = home.join("loop.md");
        fs::write(&file, "@alias/../loop.md")?;
        check_imports(&home, BTreeSet::from([file]), &[], &[])
    }

    #[test]
    fn oversized_context_fails_before_writing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().canonicalize()?;
        let target = Target { agent: "gemini", path: home.join("GEMINI.md"), common: true };
        ensure!(plan(&home, &home, target, &["x".repeat(4_194_304)], 32768).is_err());
        ensure!(!home.join("GEMINI.md").exists());
        Ok(())
    }

    #[test]
    fn html_endings_allow_idempotent_sync() -> Result<()> {
        let body = "<details>\nsummary\n</details>";
        let updated = merge(b"<div>Existing</div>", body)?;
        ensure!(updated == merge(&updated, body)?);
        Ok(())
    }

    #[test]
    fn multiline_headings_keep_word_boundaries() {
        for old in [b"First\nSecond\n===".as_slice(), b"First  \nSecond\n==="] {
            assert!(merge(old, "# First Second").is_err());
            assert!(merge(old, "# FirstSecond").is_ok());
        }
    }

    #[test]
    fn reject_ambiguous_boundaries() {
        for input in [
            format!("{END}\n{START}"),
            format!("{START}\n{END}\n{START}\n{END}"),
            format!("{START}\n{START}\n{END}"),
            format!("prose {START}\n{END}"),
            format!("~~~md\n{START}\nexample\n{END}\n~~~"),
            "```open".to_owned(),
            format!("<script type=\"text/plain\">\n{START}\nexample\n{END}\n</script>"),
            END.to_owned(),
        ] {
            assert!(merge(input.as_bytes(), "replacement").is_err());
        }
    }

    #[test]
    fn publication_rejects_modified_staging_and_installation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join("AGENTS.md");
        fs::write(&path, "original")?;
        if rustix::fs::flistxattr_query(fs::File::open(&path)?) == Err(rustix::io::Errno::NOTSUP) {
            ensure!(snapshot(&path).is_err());
            return Ok(());
        }
        let target = Target { path: path.clone(), agent: "codex", common: true };
        let change =
            plan(&root, &root, target, &["rule".to_owned()], 32768)?.context("Missing change")?;
        let pending = Pending::stage(&change, false, &mut Vec::new())?;
        fs::write(pending.recovery(), "changed")?;
        ensure!(pending.publish().is_err());
        ensure!(fs::read(&path)? == b"original");
        pending.rename(&pending.saved, pending.name)?;
        ensure!(pending.verify_installed().is_err());
        ensure!(fs::read(pending.recovery())? == b"original");
        Ok(())
    }

    #[test]
    fn publication_pins_parent_and_retains_open_inode() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let parent = root.join("parent");
        let moved = root.join("moved");
        fs::create_dir(&parent)?;
        let path = parent.join("test");
        let mut writer = fs::File::create(&path)?;
        if rustix::fs::flistxattr_query(&writer) == Err(rustix::io::Errno::NOTSUP) {
            return Ok(());
        }
        let target = Target { path: path.clone(), agent: "codex", common: true };
        let change =
            plan(&root, &root, target, &["rule".to_owned()], 32768)?.context("Missing change")?;
        let pending = Pending::stage(&change, false, &mut Vec::new())?;
        fs::rename(&parent, &moved)?;
        symlink(&root, &parent)?;
        ensure!(pending.publish().is_err());
        ensure!(!root.join("test").exists());
        fs::remove_file(&parent)?;
        fs::rename(&moved, &parent)?;
        pending.publish()?;
        writer.write_all(b"late edit")?;
        ensure!(fs::read(pending.recovery())? == b"late edit");
        pending.restore()?;
        ensure!(fs::read(path)? == b"late edit");
        Ok(())
    }

    #[test]
    fn rollback_preserves_concurrent_edit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let first = root.join("first");
        let last = root.join("last");
        fs::write(&first, "original")?;
        fs::set_permissions(&first, fs::Permissions::from_mode(0o600))?;
        if rustix::fs::flistxattr_query(fs::File::open(&first)?) == Err(rustix::io::Errno::NOTSUP) {
            ensure!(snapshot(&first).is_err());
            ensure!(fs::read_to_string(&first)? == "original");
            return Ok(());
        }
        let mut changes = Vec::new();
        for path in [first.clone(), root.join("new"), last.clone()] {
            let target = Target { path, agent: "codex", common: true };
            changes.push(
                plan(&root, &root, target, &["# Rule".to_owned()], 32768)?
                    .context("Expected a change")?,
            );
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
