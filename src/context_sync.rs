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
use tempfile::NamedTempFile;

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

fn read_rule(path: &Path) -> Result<String> {
    let mut file = open_regular(path)?;
    let meta = file.metadata()?;
    ensure!(meta.nlink() == 1 || path.starts_with("/nix/store"), "Unsafe rule link count");
    let mut body = String::new();
    file.read_to_string(&mut body)?;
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
    if let Some(meta) = metadata(&private)? {
        ensure!(meta.is_dir(), "Unsafe private root");
        for entry in fs::read_dir(&private)? {
            ensure!(!entry?.file_type()?.is_symlink(), "Linked private scope");
        }
    }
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
    // Fail closed on case aliases even for missing paths. Existing aliases
    // can also have distinct spellings on a normalizing filesystem.
    let prefix = a
        .components()
        .zip(b.components())
        .all(|(x, y)| x.as_os_str().eq_ignore_ascii_case(y.as_os_str()));
    if prefix {
        return true;
    }
    let same = |left: &Path, right: &Path| {
        if let (Ok(x), Ok(y)) = (fs::metadata(left), fs::metadata(right)) {
            x.dev() == y.dev() && x.ino() == y.ino()
        } else {
            false
        }
    };
    a.ancestors().any(|p| same(p, b)) || b.ancestors().any(|p| same(p, a))
}

fn check_paths(home: &Path, root: &Path, targets: &[Target]) -> Result<()> {
    for (index, target) in targets.iter().enumerate() {
        ensure!(
            !targets.iter().take(index).any(|prev| overlaps(&prev.path, &target.path)),
            "Overlapping instruction targets"
        );
    }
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
    for source in [
        root.join("rules"),
        root.join("rules.private"),
        root.join("global_context.toml"),
        root.join("config.toml"),
        home.join(".gemini/settings.json"),
        agent_paths::gemini_cli_system_settings_path(),
        agent_paths::gemini_cli_system_defaults_path(),
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("settings.json"),
        agent_dir(home, "CODEX_HOME", ".codex").join("config.toml"),
        agent_paths::opencode_config_dir(home).join("opencode.json"),
        agent_paths::opencode_config_dir(home).join("opencode.jsonc"),
    ] {
        let resolved = resolve_reader(&source, &mut 40)?;
        for target in targets {
            ensure!(
                !overlaps(&resolved, &target.path) && !overlaps(&source, &target.path),
                "Instruction path overlaps rule sources or configuration"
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
}

fn check_access(file: &fs::File, path: &Path) -> Result<()> {
    #[cfg(not(target_os = "macos"))]
    let _ = path;
    ensure!(
        rustix::fs::flistxattr_query(file).context("Cannot inspect access metadata")? == 0,
        "Cannot preserve extended attributes or ACLs"
    );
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
    Ok(())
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
    let mut file = open_regular(path)?;
    let opened = file.metadata()?;
    ensure!(
        (meta.dev(), meta.ino()) == (opened.dev(), opened.ino()),
        "Target changed during inspection"
    );
    check_access(&file, path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(Snapshot {
        bytes,
        mode: opened.mode() & 0o777,
        owner: Some((opened.uid(), opened.gid())),
    }))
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
    if start.is_some() {
        // A literal example in a code block is user content. Both markers
        // must parse as independent HTML comments in the original document.
        let markdown = String::from_utf8_lossy(bytes);
        let mut comments = pulldown_cmark::Parser::new(&markdown).filter_map(|event| match event {
            pulldown_cmark::Event::Html(text) if matches!(text.trim(), START | END) => Some(text),
            _ => None,
        });
        ensure!(
            comments.next().is_some_and(|s| s.trim() == START)
                && comments.next().is_some_and(|s| s.trim() == END),
            "Context markers must be standalone Markdown comments"
        );
    }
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
        let merged = [prefix, block.as_bytes(), suffix].concat();
        bounds(&merged)?;
        return Ok(merged);
    }
    check_headings(old, body)?;
    let mut bytes = old.to_vec();
    if !old.is_empty() && !old.ends_with(b"\n") {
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

fn plan(home: &Path, root: &Path, target: Target, common: &str) -> Result<Option<Change>> {
    let old = snapshot(&target.path)?;
    let bytes = old.as_ref().map_or(&[][..], |s| s.bytes.as_slice());
    let mode = old.as_ref().map_or(0o600, |s| s.mode);
    let mut private = private_rules(root, target.agent)?;
    if target.agent == "claude-code"
        && overlaps(&target.path, &resolve_reader(&home.join(".claude/CLAUDE.md"), &mut 40)?)
        && !private.is_empty()
    {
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
    let next = Snapshot {
        bytes: merge(bytes, &pieces.join("\n\n"))?,
        mode,
        owner: old.as_ref().and_then(|s| s.owner),
    };
    Ok((old.as_ref() != Some(&next)).then_some(Change { target, old, next }))
}

fn stage(path: &Path, content: &Snapshot) -> Result<NamedTempFile> {
    let parent = path.parent().context("Missing target directory")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    check_access(file.as_file(), file.path())?;
    if let Some(owner) = content.owner {
        let meta = file.as_file().metadata()?;
        ensure!(owner == (meta.uid(), meta.gid()), "Cannot preserve target ownership");
    }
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
            snapshot(path)?.is_some_and(|current| current.mode == self.next.mode
                && current.bytes == self.next.bytes
                && (self.next.owner.is_none() || self.next.owner == current.owner)),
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
            check_access(file.as_file(), file.path())?;
            file.write_all(&old.bytes)?;
            file.as_file().sync_all()?;
            file.keep()?;
        }
    }
    let mut written: Vec<&Change> = Vec::new();
    for (change, staged_file) in changes.iter().zip(staged) {
        if let Err(error) = change.apply(staged_file) {
            let mut failures = Vec::new();
            for prev in written.iter().rev() {
                if let Err(reason) = prev.rollback() {
                    failures.push(format!("{}: {reason:#}", prev.target.path.display()));
                }
            }
            let detail = if failures.is_empty() {
                "prior writes rolled back".to_owned()
            } else {
                format!("rollback failed for {}", failures.join(", "))
            };
            return Err(error).with_context(|| {
                format!("Context update failed for {}: {detail}", change.target.agent)
            });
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
    let base = directories::BaseDirs::new().context("Missing home directory")?;
    let home = base.home_dir().canonicalize()?;
    let root = Config::get_config_dir()?;
    ensure!(root.is_absolute(), "Expected absolute configuration directory");
    let root_dir = root.canonicalize()?;
    let common = public_rules(&root_dir)?;
    let mut changes = Vec::new();
    let mut selected = targets(&home, &args.agent, &common)?;
    for target in &mut selected {
        if let Ok(relative) = target.path.strip_prefix(base.home_dir()) {
            target.path = home.join(relative);
        }
    }
    check_paths(&home, &root_dir, &selected)?;
    for target in selected {
        let agent = target.agent;
        if let Some(change) = plan(&home, &root_dir, target, &common)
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
            format!("~~~md\n{START}\nexample\n{END}\n~~~"),
            "```open".to_owned(),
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
        if rustix::fs::flistxattr_query(fs::File::open(&first)?) == Err(rustix::io::Errno::NOTSUP) {
            ensure!(snapshot(&first).is_err());
            ensure!(fs::read_to_string(&first)? == "original");
            return Ok(());
        }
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
