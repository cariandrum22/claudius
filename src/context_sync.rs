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
        let active = home_path(home, codex.with_file_name("AGENTS.override.md"));
        ensure!(
            snapshot(&active)?.is_none_or(|s| s.bytes.iter().all(u8::is_ascii_whitespace)),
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
    let prefix = |x: &Path, y: &Path| {
        x.components()
            .zip(y.components())
            .all(|(l, r)| l.as_os_str().eq_ignore_ascii_case(r.as_os_str()))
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

fn gemini_readers(home: &Path, settings: &BTreeSet<PathBuf>) -> Result<BTreeSet<PathBuf>> {
    let mut readers = BTreeSet::new();
    for file in settings {
        if metadata(file)?.is_none() {
            continue;
        }
        let mut json = String::new();
        open_regular(&file.canonicalize()?)?.read_to_string(&mut json)?;
        json_strip_comments::strip_comments_in_place(&mut json)
            .context("Invalid Gemini settings")?;
        let value: serde_json::Value =
            serde_json::from_str(&json).map_err(|_| anyhow::anyhow!("Invalid Gemini settings"))?;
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
                        && Path::new(name).components().all(|c| matches!(c, Component::Normal(_))),
                    "Unsafe Gemini context filename"
                );
                if !matches!(name, "GEMINI.md" | "AGENTS.md") {
                    readers.insert(home.join(".gemini").join(name));
                }
            }
        }
    }
    Ok(readers)
}

fn check_paths(home: &Path, root: &Path, targets: &[Target], common: &str) -> Result<()> {
    for (index, target) in targets.iter().enumerate() {
        ensure!(
            !targets.iter().take(index).any(|prev| overlaps(&prev.path, &target.path)),
            "Overlapping instruction targets"
        );
    }
    let settings = gemini_settings(home)?;
    let extra = gemini_readers(home, &settings).context("Inspecting Gemini settings")?;
    if targets.iter().any(|t| matches!(t.agent, "gemini" | "antigravity")) {
        for file in &extra {
            ensure!(!has_block(file)?, "Reconcile additional Gemini context");
            check_dedicated(file, common)?;
        }
    }
    let readers = [
        ("codex", agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.override.md")),
        ("codex", agent_dir(home, "CODEX_HOME", ".codex").join("AGENTS.md")),
        ("opencode", agent_paths::opencode_config_dir(home).join("AGENTS.md")),
        ("gemini", home.join(".gemini/AGENTS.md")),
        ("gemini", home.join(".gemini/GEMINI.md")),
        ("antigravity", agent_paths::antigravity_shared_config_dir(home).join("AGENTS.md")),
        ("antigravity", home.join(".gemini/config/GEMINI.md")),
        ("claude-code", agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("CLAUDE.md")),
        ("claude-code", home.join(".claude/CLAUDE.md")),
    ];
    for (reader, file) in readers.into_iter().chain(extra.into_iter().map(|path| ("gemini", path)))
    {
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
    check_sources(home, root, targets, settings)
}

fn check_sources(
    home: &Path,
    root: &Path,
    targets: &[Target],
    settings: BTreeSet<PathBuf>,
) -> Result<()> {
    for source in [
        root.join("rules"),
        root.join("rules.private"),
        root.join("global_context.toml"),
        crate::app_config::AppConfig::config_path()?,
        agent_dir(home, "CLAUDE_CONFIG_DIR", ".claude").join("settings.json"),
        agent_dir(home, "CODEX_HOME", ".codex").join("config.toml"),
        agent_paths::opencode_config_dir(home).join("opencode.json"),
        agent_paths::opencode_config_dir(home).join("opencode.jsonc"),
    ]
    .into_iter()
    .chain(settings)
    {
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
    label: Option<Vec<u8>>,
}

fn check_access(file: &fs::File, path: &Path) -> Result<Option<Vec<u8>>> {
    #[cfg(not(target_os = "macos"))]
    let _ = path;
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
    let mut file = open_regular(path)?;
    let opened = file.metadata()?;
    ensure!(
        (meta.dev(), meta.ino()) == (opened.dev(), opened.ino()),
        "Target changed during inspection"
    );
    let label = check_access(&file, path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(Snapshot {
        bytes,
        mode: opened.mode() & 0o777,
        label,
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

fn plan(home: &Path, root: &Path, target: Target, common: &[String]) -> Result<Option<Change>> {
    let old = snapshot(&target.path)?;
    let bytes = old.as_ref().map_or(&[][..], |s| s.bytes.as_slice());
    let mode = old.as_ref().map_or(0o600, |s| s.mode);
    let mut private = private_rules(root, target.agent)?;
    if target.agent == "claude-code"
        && overlaps(&target.path, &resolve_reader(&home.join(".claude/CLAUDE.md"), &mut 40)?)
        && !private.is_empty()
    {
        let native = home_path(home, agent_paths::opencode_config_dir(home).join("AGENTS.md"));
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
        pieces.extend_from_slice(common);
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
        label: old.as_ref().and_then(|s| s.label.clone()),
        owner: old.as_ref().and_then(|s| s.owner),
    };
    Ok((old.as_ref() != Some(&next)).then_some(Change { target, old, next }))
}

fn stage(path: &Path, content: &Snapshot) -> Result<NamedTempFile> {
    let parent = path.parent().context("Missing target directory")?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    let label = check_access(file.as_file(), file.path())?;
    if let Some(owner) = content.owner {
        ensure!(label == content.label, "Cannot preserve SELinux label");
        let meta = file.as_file().metadata()?;
        ensure!(owner == (meta.uid(), meta.gid()), "Cannot preserve target ownership");
    }
    file.write_all(&content.bytes)?;
    file.as_file().set_permissions(fs::Permissions::from_mode(content.mode))?;
    file.as_file().sync_all()?;
    Ok(file)
}

// Keep the displaced inode until its actual contents have been checked.
// Disarm tempfile cleanup before exchanging: an error must never unlink
// another writer's file. Leave a recovery path on a second conflict.
fn exchange(
    path: &Path,
    staged: NamedTempFile,
    expected: &Snapshot,
    replacement: &Snapshot,
) -> Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    let (_, saved) = staged.keep()?;
    let swap = || renameat_with(CWD, &saved, CWD, path, RenameFlags::EXCHANGE);
    swap().with_context(|| format!("Cannot exchange files, staged copy at {}", saved.display()))?;
    let matches = |p: &Path, value: &Snapshot| snapshot(p).is_ok_and(|s| s.as_ref() == Some(value));
    if matches(&saved, expected) {
        fs::remove_file(&saved)?;
        return Ok(());
    }
    if matches(path, replacement) && swap().is_ok() && matches(&saved, replacement) {
        fs::remove_file(&saved)?;
        bail!("Concurrent edit restored");
    }
    bail!("Concurrent edit during exchange, inspect {}", saved.display())
}

impl Change {
    fn apply(&self, staged_file: NamedTempFile, replacement: &Snapshot) -> Result<()> {
        let path = &self.target.path;
        ensure!(snapshot(path)? == self.old, "Target changed during sync");
        if let Some(old) = &self.old {
            exchange(path, staged_file, old, replacement)?;
        } else {
            staged_file.persist_noclobber(path)?;
        }
        Ok(())
    }

    fn rollback(&self, installed: &Snapshot) -> Result<()> {
        use rustix::fs::{renameat_with, RenameFlags, CWD};
        let path = &self.target.path;
        ensure!(
            snapshot(path)?.as_ref() == Some(installed),
            "Concurrent modification during rollback"
        );
        if let Some(old) = &self.old {
            exchange(path, stage(path, old)?, installed, old)?;
        } else {
            let dir = tempfile::tempdir_in(path.parent().context("Missing parent")?)?.keep();
            let saved = dir.join("displaced");
            renameat_with(CWD, path, CWD, &saved, RenameFlags::NOREPLACE)?;
            if !snapshot(&saved).is_ok_and(|s| s.as_ref() == Some(installed)) {
                renameat_with(CWD, &saved, CWD, path, RenameFlags::NOREPLACE)
                    .with_context(|| format!("Concurrent edit retained at {}", saved.display()))?;
                fs::remove_dir(dir)?;
                bail!("Concurrent edit restored during rollback");
            }
            fs::remove_file(saved)?;
            fs::remove_dir(dir)?;
        }
        Ok(())
    }
}

fn apply(changes: &[Change], backup: bool) -> Result<()> {
    let mut staged = Vec::new();
    for change in changes {
        let path = &change.target.path;
        let staged_target = stage(path, &change.next)?;
        let installed = snapshot(staged_target.path())?.context("Missing staged target")?;
        staged.push((staged_target, installed));
        if let Some(old) = change.old.as_ref().filter(|_| backup) {
            let mut file = tempfile::Builder::new()
                .prefix(".claudius-context-")
                .suffix(".bak")
                .tempfile_in(path.parent().context("Missing parent")?)?;
            ensure!(
                check_access(file.as_file(), file.path())? == old.label,
                "Cannot preserve backup label"
            );
            file.write_all(&old.bytes)?;
            file.as_file().sync_all()?;
            file.keep()?;
        }
    }
    let mut written: Vec<(&Change, Snapshot)> = Vec::new();
    for (change, (staged_file, installed)) in changes.iter().zip(staged) {
        if let Err(error) = change.apply(staged_file, &installed) {
            let mut failures = Vec::new();
            for (prev, prior) in written.iter().rev() {
                if let Err(reason) = prev.rollback(prior) {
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
        written.push((change, installed));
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
    let mut common = vec![public_rules(&root_dir)?];
    common.extend(private_rules(&root_dir, "shared")?);
    let mut changes = Vec::new();
    let discovery = common.join("\n\n");
    let mut selected = targets(&home, &args.agent, &discovery)?;
    for target in &mut selected {
        target.path = home_path(&home, target.path.clone());
    }
    check_paths(&home, &root_dir, &selected, &discovery).context("Checking paths")?;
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
        let before = snapshot(&first)?.context("missing original")?;
        let staged = stage(&first, &before)?;
        fs::write(&first, "edited during exchange")?;
        ensure!(exchange(&first, staged, &before, &before).is_err());
        ensure!(fs::read_to_string(&first)? == "edited during exchange");
        fs::write(&first, "original")?;
        let mut changes = Vec::new();
        for path in [first.clone(), root.join("new"), last.clone()] {
            let target = Target { path, agent: "codex", common: true };
            changes.push(
                plan(&root, &root, target, &["# Rule".to_owned()])?.context("Expected a change")?,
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
