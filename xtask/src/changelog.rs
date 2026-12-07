//! `cargo xtask changelog`: per-PR changelog fragments in `changelog.d/`
//! (WP-4737; `changelog.d/README.md`; `spec/harness.md` "CI", step 0).
//!
//! New changelog entries live as one file per pull request under
//! `changelog.d/<slug>.md` instead of editing `CHANGELOG.md` directly, so
//! parallel pull requests never conflict on `CHANGELOG.md`. At release time,
//! `cargo xtask changelog` folds every fragment under `## [Unreleased]` in
//! deterministic order (Keep a Changelog kind order, then ascending WP
//! number, then filename) and removes the folded fragments while keeping
//! `changelog.d/README.md`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The directory holding per-PR changelog fragments, relative to the repo root.
pub const DIR: &str = "changelog.d";

/// The changelog file that fragments fold into, relative to the repo root.
pub const CHANGELOG: &str = "CHANGELOG.md";

/// The documentation file inside [`DIR`] that is never treated as a fragment
/// and never deleted by a fold.
const README: &str = "README.md";

/// The `## [Unreleased]` anchor heading inside [`CHANGELOG`].
const UNRELEASED: &str = "## [Unreleased]";

const USAGE: &str = "\
usage: cargo xtask changelog [--check | --preview | --write]

Folds changelog.d/*.md fragments into CHANGELOG.md under `## [Unreleased]`
(changelog.d/README.md).

  (no option)   validate all fragments in changelog.d/, fold them into
                CHANGELOG.md in deterministic order (Keep a Changelog kind,
                ascending WP number, filename), and remove the folded
                fragment files (keeps changelog.d/README.md; no-op if none)
  --write       explicit alias for the default fold mode
  --check       validate all fragments in changelog.d/ and the `## [Unreleased]`
                anchor in CHANGELOG.md without modifying any file
                (`cargo xtask ci --step lints` runs this)
  --preview     validate all fragments and print the resulting CHANGELOG.md
                to stdout without modifying any file or deleting fragments
  -h, --help    print this message
";

/// Keep a Changelog section kinds, in canonical output order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Added,
    Changed,
    Deprecated,
    Removed,
    Fixed,
    Security,
}

impl Kind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "Added" => Some(Self::Added),
            "Changed" => Some(Self::Changed),
            "Deprecated" => Some(Self::Deprecated),
            "Removed" => Some(Self::Removed),
            "Fixed" => Some(Self::Fixed),
            "Security" => Some(Self::Security),
            _ => None,
        }
    }
}

/// Secondary sort key extracted from the first `WP-<num>[a-z]` token in a
/// heading's parenthesized tag. Numbered entries sort ascending before
/// unnumbered entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WpKey {
    Numbered(u64, char),
    Unnumbered,
}

/// One validated `### <Kind>...` section parsed from a fragment file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Section {
    kind: Kind,
    wp_key: WpKey,
    filename: String,
    index: usize,
    heading: String,
    body: String,
}

/// Outcome of folding fragments into `CHANGELOG.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldSummary {
    pub fragments: usize,
    pub sections: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Write,
    Check,
    Preview,
}

/// Entry point for `cargo xtask changelog`.
pub fn main(args: impl Iterator<Item = String>) -> ExitCode {
    let mode = match parse_args(args) {
        Ok(Some(mode)) => mode,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            eprint!("xtask changelog: {msg}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let root = crate::util::repo_root();
    match mode {
        Mode::Check => match load_and_plan(&root) {
            Ok(plan) => {
                eprintln!(
                    "xtask changelog: {} fragment(s) valid ({} section(s))",
                    plan.fragment_paths.len(),
                    plan.section_count
                );
                ExitCode::SUCCESS
            }
            Err(problems) => fail(&problems),
        },
        Mode::Preview => match preview(&root) {
            Ok(rendered) => {
                let mut stdout = std::io::stdout().lock();
                if let Err(err) = stdout.write_all(rendered.as_bytes())
                    && err.kind() != std::io::ErrorKind::BrokenPipe
                {
                    eprintln!("xtask changelog: write stdout failed: {err}");
                    return ExitCode::FAILURE;
                }
                ExitCode::SUCCESS
            }
            Err(problems) => fail(&problems),
        },
        Mode::Write => match fold(&root) {
            Ok(summary) if summary.fragments == 0 => {
                eprintln!("xtask changelog: no fragments to fold in {DIR}/");
                ExitCode::SUCCESS
            }
            Ok(summary) => {
                eprintln!(
                    "xtask changelog: folded {} fragment(s) ({} section(s)) into {CHANGELOG}",
                    summary.fragments, summary.sections
                );
                ExitCode::SUCCESS
            }
            Err(problems) => fail(&problems),
        },
    }
}

fn fail(problems: &[String]) -> ExitCode {
    for p in problems {
        eprintln!("xtask changelog: {p}");
    }
    ExitCode::FAILURE
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Mode>, String> {
    let mut mode: Option<Mode> = None;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--check" => set_mode(&mut mode, Mode::Check)?,
            "--preview" => set_mode(&mut mode, Mode::Preview)?,
            "--write" => set_mode(&mut mode, Mode::Write)?,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(Some(mode.unwrap_or(Mode::Write)))
}

fn set_mode(slot: &mut Option<Mode>, next: Mode) -> Result<(), String> {
    if slot.is_some() {
        return Err("`--check`, `--preview`, and `--write` are mutually exclusive".to_owned());
    }
    *slot = Some(next);
    Ok(())
}

/// Validates every fragment in `changelog.d/` and the `## [Unreleased]` anchor
/// in `CHANGELOG.md` without modifying any file. Used by `cargo xtask ci --step lints`.
pub fn check(root: &Path) -> Result<(), Vec<String>> {
    load_and_plan(root).map(|_| ())
}

/// Returns the exact resulting `CHANGELOG.md` after folding all fragments in
/// `changelog.d/`, without touching disk.
pub fn preview(root: &Path) -> Result<String, Vec<String>> {
    load_and_plan(root).map(|plan| plan.rendered)
}

/// Validates all fragments in `changelog.d/`, folds them into `CHANGELOG.md`
/// under `## [Unreleased]`, and deletes the folded fragment files (preserving
/// `changelog.d/README.md`). Zero fragments is a no-op that leaves
/// `CHANGELOG.md` untouched.
pub fn fold(root: &Path) -> Result<FoldSummary, Vec<String>> {
    let plan = load_and_plan(root)?;
    if plan.fragment_paths.is_empty() {
        return Ok(FoldSummary { fragments: 0, sections: 0 });
    }
    let changelog_path = root.join(CHANGELOG);
    std::fs::write(&changelog_path, &plan.rendered)
        .map_err(|e| vec![format!("{CHANGELOG}: cannot write: {e}")])?;
    let mut remove_errors = Vec::new();
    for path in &plan.fragment_paths {
        if let Err(e) = std::fs::remove_file(path) {
            let rel = path.strip_prefix(root).unwrap_or(path).display();
            remove_errors.push(format!("{rel}: cannot remove after fold: {e}"));
        }
    }
    if !remove_errors.is_empty() {
        return Err(remove_errors);
    }
    Ok(FoldSummary { fragments: plan.fragment_paths.len(), sections: plan.section_count })
}

struct Plan {
    fragment_paths: Vec<PathBuf>,
    section_count: usize,
    rendered: String,
}

fn load_and_plan(root: &Path) -> Result<Plan, Vec<String>> {
    let mut problems = Vec::new();

    let changelog_path = root.join(CHANGELOG);
    let changelog = match std::fs::read_to_string(&changelog_path) {
        Ok(text) => Some(text),
        Err(e) => {
            problems.push(format!("{CHANGELOG}: cannot read: {e}"));
            None
        }
    };
    if let Some(ref text) = changelog
        && let Err(errs) = find_unreleased_anchor(text)
    {
        problems.extend(errs);
    }

    let mut fragment_paths = Vec::new();
    let mut sections = Vec::new();
    let dir = root.join(DIR);
    if dir.exists() {
        if dir.is_dir() {
            match read_sorted_entries(&dir) {
                Ok(entries) => {
                    for entry in entries {
                        process_entry(
                            root,
                            &entry,
                            &mut fragment_paths,
                            &mut sections,
                            &mut problems,
                        );
                    }
                }
                Err(e) => problems.push(format!("{DIR}: cannot read directory: {e}")),
            }
        } else {
            problems.push(format!("{DIR}: expected a directory"));
        }
    }

    if !problems.is_empty() {
        return Err(problems);
    }

    let changelog = changelog.expect("changelog readable when problems is empty");
    let section_count = sections.len();
    let rendered = if sections.is_empty() {
        changelog
    } else {
        sections.sort_by(|a, b| {
            (a.kind, a.wp_key, a.filename.as_str(), a.index).cmp(&(
                b.kind,
                b.wp_key,
                b.filename.as_str(),
                b.index,
            ))
        });
        let folded = render_sections(&sections);
        insert_folded(&changelog, &folded)?
    };

    Ok(Plan { fragment_paths, section_count, rendered })
}

fn read_sorted_entries(dir: &Path) -> std::io::Result<Vec<std::fs::DirEntry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        entries.push(entry?);
    }
    entries.sort_by_key(std::fs::DirEntry::file_name);
    Ok(entries)
}

fn process_entry(
    root: &Path,
    entry: &std::fs::DirEntry,
    fragment_paths: &mut Vec<PathBuf>,
    sections: &mut Vec<Section>,
    problems: &mut Vec<String>,
) {
    let path = entry.path();
    let rel = path.strip_prefix(root).unwrap_or(&path).display().to_string();
    let raw_name = entry.file_name();
    let Some(name) = raw_name.to_str() else {
        problems.push(format!("{rel}: filename must be valid UTF-8"));
        return;
    };
    let file_type = match entry.file_type() {
        Ok(ft) => ft,
        Err(e) => {
            problems.push(format!("{rel}: cannot inspect entry: {e}"));
            return;
        }
    };
    if name == README {
        if !file_type.is_file() {
            problems.push(format!("{rel}: expected a regular file"));
        }
        return;
    }
    if file_type.is_dir() {
        problems.push(format!("{rel}: subdirectories are not allowed under {DIR}/"));
        return;
    }
    if !file_type.is_file() {
        problems.push(format!("{rel}: only regular fragment files are allowed under {DIR}/"));
        return;
    }
    if let Err(reason) = validate_filename(name) {
        problems.push(format!("{rel}: {reason}"));
        return;
    }
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            problems.push(format!("{rel}: cannot read: {e}"));
            return;
        }
    };
    if bytes.contains(&0) {
        problems.push(format!("{rel}: fragment contains NUL bytes (must be UTF-8 text)"));
        return;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        problems.push(format!("{rel}: fragment is not valid UTF-8"));
        return;
    };
    match parse_fragment(&rel, name, text) {
        Ok(parsed) => {
            fragment_paths.push(path);
            sections.extend(parsed);
        }
        Err(errs) => problems.extend(errs),
    }
}

fn validate_filename(name: &str) -> Result<(), &'static str> {
    if name.starts_with('.') {
        return Err("hidden files are not allowed in changelog.d/");
    }
    let Some(stem) = name.strip_suffix(".md") else {
        return Err("fragment filename must end in `.md`");
    };
    if stem.is_empty()
        || !stem.as_bytes()[0].is_ascii_alphanumeric()
        || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(
            "invalid fragment filename (start with an ASCII letter or digit and use only ASCII \
             alphanumerics, `-`, `_`, and `.md`)",
        );
    }
    Ok(())
}

fn is_conflict_marker(line: &str) -> bool {
    line.starts_with("<<<<<<<")
        || line == "======="
        || line.starts_with("======= ")
        || line.starts_with(">>>>>>>")
}

#[allow(clippy::too_many_lines, reason = "single pass validator collecting every line diagnostic")]
fn parse_fragment(rel: &str, filename: &str, text: &str) -> Result<Vec<Section>, Vec<String>> {
    let mut problems = Vec::new();
    if text.contains('\r') {
        problems.push(format!("{rel}:1: file uses CRLF line endings; use LF"));
        return Err(problems);
    }
    for (idx, line) in text.lines().enumerate() {
        if is_conflict_marker(line) {
            problems.push(format!("{rel}:{}: contains git conflict marker", idx + 1));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    if text.trim().is_empty() {
        return Err(vec![format!("{rel}:1: fragment is empty")]);
    }

    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;

    if lines[0].trim().is_empty() {
        problems.push(format!("{rel}:1: unexpected leading blank line before section heading"));
        while i < lines.len() && lines[i].trim().is_empty() {
            i += 1;
        }
    }

    let mut end = lines.len();
    if end > i && lines[end - 1].trim().is_empty() {
        problems.push(format!("{rel}:{end}: unexpected trailing blank line at end of fragment"));
        while end > i && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
    }

    let mut sections = Vec::new();
    while i < end {
        let line = lines[i];
        let line_no = i + 1;

        if line == UNRELEASED || line.starts_with("## ") || line.starts_with("# ") {
            problems.push(format!(
                "{rel}:{line_no}: unexpected heading `{line}`; fragments must contain only \
                 `### <Kind>` sections (do not include `{UNRELEASED}`)"
            ));
            i += 1;
            while i < end && lines[i].trim().is_empty() {
                i += 1;
            }
            continue;
        }

        if !line.starts_with("### ") {
            if line.starts_with("###") {
                problems.push(format!(
                    "{rel}:{line_no}: invalid heading `{line}`; expected `### <Kind>` or \
                     `### <Kind> (<tag>)`"
                ));
            } else {
                problems.push(format!(
                    "{rel}:{line_no}: expected `### <Kind>` section heading, found `{line}`"
                ));
            }
            i += 1;
            continue;
        }

        let (kind, wp_key) = match parse_heading(line) {
            Ok((k, tag)) => (k, extract_wp_key(tag)),
            Err(msg) => {
                problems.push(format!("{rel}:{line_no}: {msg}"));
                (Kind::Added, WpKey::Unnumbered)
            }
        };
        let heading = line;
        let heading_line_no = line_no;
        i += 1;

        if i >= end {
            problems.push(format!("{rel}:{heading_line_no}: section `{heading}` has no bullets"));
            break;
        }

        if lines[i].is_empty() {
            i += 1;
        } else if lines[i].trim().is_empty() {
            problems.push(format!(
                "{rel}:{}: blank line after heading `{heading}` contains whitespace",
                i + 1
            ));
            i += 1;
        } else {
            problems.push(format!("{rel}:{}: missing blank line after heading `{heading}`", i + 1));
        }

        let mut body: Vec<&str> = Vec::new();
        let mut saw_bullet = false;
        let mut prev_blank = false;

        while i < end {
            let l = lines[i];
            let lno = i + 1;

            if l.starts_with("### ") || l.starts_with("## ") || l.starts_with("# ") {
                if !body.is_empty() && !prev_blank {
                    problems.push(format!("{rel}:{lno}: missing blank line before heading `{l}`"));
                }
                break;
            }
            if l.is_empty() {
                if prev_blank || body.is_empty() {
                    problems.push(format!("{rel}:{lno}: consecutive blank lines are not allowed"));
                } else {
                    prev_blank = true;
                }
                i += 1;
                continue;
            }
            if l.trim().is_empty() {
                problems.push(format!("{rel}:{lno}: whitespace-only line is not allowed"));
                i += 1;
                continue;
            }

            if prev_blank {
                body.push("");
                prev_blank = false;
            }

            if let Some(after_dash) = l.strip_prefix("- ") {
                if after_dash.trim().is_empty() {
                    problems.push(format!("{rel}:{lno}: empty bullet item"));
                }
                saw_bullet = true;
                body.push(l);
            } else if l.starts_with("  ") {
                if !saw_bullet {
                    problems.push(format!(
                        "{rel}:{lno}: indented continuation line before any `- ` bullet item"
                    ));
                }
                body.push(l);
            } else {
                problems.push(format!(
                    "{rel}:{lno}: expected a `- ` bullet item or 2-space-indented continuation \
                     line, found `{l}`"
                ));
                body.push(l);
            }
            i += 1;
        }

        if body.is_empty() {
            problems.push(format!("{rel}:{heading_line_no}: section `{heading}` has no bullets"));
        } else {
            let index = sections.len();
            sections.push(Section {
                kind,
                wp_key,
                filename: filename.to_owned(),
                index,
                heading: heading.to_owned(),
                body: body.join("\n"),
            });
        }
    }

    if problems.is_empty() { Ok(sections) } else { Err(problems) }
}

fn parse_heading(line: &str) -> Result<(Kind, Option<&str>), String> {
    if line.ends_with([' ', '\t']) {
        return Err(format!("heading `{line}` has trailing whitespace"));
    }
    let rest = &line[4..];
    if rest.is_empty() {
        return Err("missing heading kind after `### `".to_owned());
    }
    let (kind_str, tag) = match rest.split_once(' ') {
        Some((k, tail)) => (k, Some(tail)),
        None => (rest, None),
    };
    let Some(kind) = Kind::parse(kind_str) else {
        return Err(format!(
            "unknown heading kind `{kind_str}`; expected one of Added, Changed, Deprecated, \
             Removed, Fixed, Security"
        ));
    };
    let Some(tail) = tag else {
        return Ok((kind, None));
    };
    if !tail.starts_with('(') || !tail.ends_with(')') || !balanced_outer_parens(tail) {
        return Err(format!(
            "invalid heading tag `{tail}`; expected parenthesized tag like `(WP-4737)`"
        ));
    }
    let inner = &tail[1..tail.len() - 1];
    if inner.is_empty() || inner != inner.trim() {
        return Err(format!(
            "invalid heading tag `{tail}`; tag inside parentheses must be trimmed"
        ));
    }
    Ok((kind, Some(inner)))
}

/// Whether `s` starts with `(`, ends with the matching `)`, and never closes
/// back to depth 0 before the final byte.
fn balanced_outer_parens(s: &str) -> bool {
    let mut depth = 0usize;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
                if depth == 0 && idx + 1 != s.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn extract_wp_key(tag: Option<&str>) -> WpKey {
    let Some(tag) = tag else {
        return WpKey::Unnumbered;
    };
    let bytes = tag.as_bytes();
    let mut pos = 0;
    while let Some(rel) = tag[pos..].find("WP-") {
        let start = pos + rel;
        let boundary_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after = start + 3;
        if boundary_ok && after < bytes.len() {
            let digits_end = bytes[after..]
                .iter()
                .position(|b| !b.is_ascii_digit())
                .map_or(bytes.len(), |n| after + n);
            if digits_end > after
                && let Ok(num) = tag[after..digits_end].parse::<u64>()
            {
                let suffix = if digits_end < bytes.len()
                    && bytes[digits_end].is_ascii_lowercase()
                    && (digits_end + 1 == bytes.len()
                        || !bytes[digits_end + 1].is_ascii_alphanumeric())
                {
                    char::from(bytes[digits_end])
                } else {
                    '\0'
                };
                return WpKey::Numbered(num, suffix);
            }
        }
        pos = after;
    }
    WpKey::Unnumbered
}

fn render_sections(sections: &[Section]) -> String {
    let mut out = String::new();
    for (idx, section) in sections.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n\n");
        }
        let _ = write!(out, "{}\n\n{}", section.heading, section.body);
    }
    out
}

/// Returns `(heading_end, line_end)` byte offsets of the unique
/// `## [Unreleased]` heading line in `changelog`.
fn find_unreleased_anchor(changelog: &str) -> Result<(usize, usize), Vec<String>> {
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    let mut offset = 0;
    for (idx, chunk) in changelog.split_inclusive('\n').enumerate() {
        let line = chunk.strip_suffix('\n').unwrap_or(chunk);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line == UNRELEASED {
            found.push((idx + 1, offset + line.len(), offset + chunk.len()));
        }
        offset += chunk.len();
    }
    match found.as_slice() {
        [] => Err(vec![format!("{CHANGELOG}: missing `{UNRELEASED}` heading")]),
        [(_, heading_end, line_end)] => Ok((*heading_end, *line_end)),
        [_, rest @ ..] => Err(rest
            .iter()
            .map(|(line_no, _, _)| {
                format!("{CHANGELOG}:{line_no}: duplicate `{UNRELEASED}` heading")
            })
            .collect()),
    }
}

fn insert_folded(changelog: &str, folded: &str) -> Result<String, Vec<String>> {
    let (heading_end, line_end) = find_unreleased_anchor(changelog)?;
    if folded.is_empty() {
        return Ok(changelog.to_owned());
    }
    let prefix = &changelog[..heading_end];
    let rest = changelog[line_end..].trim_start_matches('\n');
    let mut out = String::with_capacity(changelog.len() + folded.len() + 4);
    out.push_str(prefix);
    out.push_str("\n\n");
    out.push_str(folded);
    if rest.is_empty() {
        out.push('\n');
    } else {
        out.push_str("\n\n");
        out.push_str(rest);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("xtask-changelog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (rel, bytes) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        dir
    }

    const BASE_CHANGELOG: &str = "\
# Changelog

All notable changes to kiln are documented in this file.

## [Unreleased]

### Fixed (WP-4700)

- Existing unreleased bullet line one
  and continuation line two.

## [1.4.0] - 2026-12-01

### Added

- Previous release entry.
";

    #[test]
    fn empty_dir_is_clean_noop() {
        let dir = tree(
            "empty",
            &[
                ("CHANGELOG.md", BASE_CHANGELOG.as_bytes()),
                ("changelog.d/README.md", b"# Changelog fragments\n"),
            ],
        );
        assert_eq!(check(&dir), Ok(()));
        assert_eq!(preview(&dir).unwrap(), BASE_CHANGELOG);
        assert_eq!(fold(&dir).unwrap(), FoldSummary { fragments: 0, sections: 0 });
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), BASE_CHANGELOG);
        assert!(dir.join("changelog.d/README.md").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fold_is_deterministic_lossless_and_preserves_readme() {
        let frag_fixed = b"\
### Fixed (WP-4708)

- Fix one with `inline code` and exact wrap
  on line two.
- Fix two.
";
        let frag_changed = b"\
### Changed (WP-4727)

- Derive mask from `ALL`.
";
        let frag_added = b"\
### Added (WP-4729)

- Extend driver compat inference.
";
        let dir = tree(
            "fold",
            &[
                ("CHANGELOG.md", BASE_CHANGELOG.as_bytes()),
                ("changelog.d/README.md", b"# Readme\n"),
                ("changelog.d/wp-4708.md", frag_fixed),
                ("changelog.d/wp-4727.md", frag_changed),
                ("changelog.d/wp-4729.md", frag_added),
            ],
        );

        assert_eq!(check(&dir), Ok(()));
        let expected = "\
# Changelog

All notable changes to kiln are documented in this file.

## [Unreleased]

### Added (WP-4729)

- Extend driver compat inference.

### Changed (WP-4727)

- Derive mask from `ALL`.

### Fixed (WP-4708)

- Fix one with `inline code` and exact wrap
  on line two.
- Fix two.

### Fixed (WP-4700)

- Existing unreleased bullet line one
  and continuation line two.

## [1.4.0] - 2026-12-01

### Added

- Previous release entry.
";

        // --preview returns exact result without modifying disk.
        assert_eq!(preview(&dir).unwrap(), expected);
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), BASE_CHANGELOG);
        assert!(dir.join("changelog.d/wp-4708.md").is_file());
        assert!(dir.join("changelog.d/wp-4727.md").is_file());
        assert!(dir.join("changelog.d/wp-4729.md").is_file());

        // fold writes exact result and removes only fragments, preserving README.md.
        assert_eq!(fold(&dir).unwrap(), FoldSummary { fragments: 3, sections: 3 });
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), expected);
        assert!(dir.join("changelog.d/README.md").is_file());
        assert!(!dir.join("changelog.d/wp-4708.md").exists());
        assert!(!dir.join("changelog.d/wp-4727.md").exists());
        assert!(!dir.join("changelog.d/wp-4729.md").exists());

        // Second fold is a clean no-op.
        assert_eq!(fold(&dir).unwrap(), FoldSummary { fragments: 0, sections: 0 });
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grouping_orders_by_kind_wp_number_and_filename_including_multi_section_and_multi_pr() {
        let dir = tree(
            "order",
            &[
                ("CHANGELOG.md", b"# Changelog\n\n## [Unreleased]\n\n## [1.4.0]\n"),
                ("changelog.d/README.md", b"# Readme\n"),
                ("changelog.d/zz-untagged.md", b"### Fixed\n\n- Plain fixed.\n"),
                ("changelog.d/wp-4670-pr4.md", b"### Added (WP-4670)\n\n- PR4 deduction.\n"),
                ("changelog.d/wp-4670-pr3.md", b"### Added (WP-4670)\n\n- PR3 alias.\n"),
                (
                    "changelog.d/wp-4703.md",
                    b"### Changed (WP-4703)\n\n- Change A.\n\n### Added (WP-4703)\n\n- Add B.\n",
                ),
                ("changelog.d/wp-4711.md", b"### Fixed (WP-4711, WP-4715)\n\n- Dtor fix.\n"),
                ("changelog.d/wp-068a.md", b"### Fixed (WP-068a)\n\n- Early WP.\n"),
                ("changelog.d/sec.md", b"### Security (WP-4900)\n\n- Harden parser.\n"),
                ("changelog.d/dep.md", b"### Deprecated (WP-4800)\n\n- Old flag.\n"),
                ("changelog.d/rem.md", b"### Removed (WP-4850)\n\n- Gone flag.\n"),
            ],
        );

        let rendered = preview(&dir).unwrap();
        let expected = "\
# Changelog

## [Unreleased]

### Added (WP-4670)

- PR3 alias.

### Added (WP-4670)

- PR4 deduction.

### Added (WP-4703)

- Add B.

### Changed (WP-4703)

- Change A.

### Deprecated (WP-4800)

- Old flag.

### Removed (WP-4850)

- Gone flag.

### Fixed (WP-068a)

- Early WP.

### Fixed (WP-4711, WP-4715)

- Dtor fix.

### Fixed

- Plain fixed.

### Security (WP-4900)

- Harden parser.

## [1.4.0]
";
        assert_eq!(rendered, expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fold_into_unreleased_at_eof() {
        let dir = tree(
            "eof",
            &[
                ("CHANGELOG.md", b"# Changelog\n\n## [Unreleased]\n"),
                ("changelog.d/wp-1.md", b"### Added (WP-1)\n\n- First entry.\n"),
            ],
        );
        let rendered = preview(&dir).unwrap();
        assert_eq!(
            rendered,
            "# Changelog\n\n## [Unreleased]\n\n### Added (WP-1)\n\n- First entry.\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn check_rejects_all_malformed_fragments() {
        let dir = tree(
            "bad",
            &[
                ("CHANGELOG.md", BASE_CHANGELOG.as_bytes()),
                ("changelog.d/README.md", b"# Readme\n"),
                ("changelog.d/empty.md", b"   \n\n"),
                ("changelog.d/no-heading.md", b"- Just a bullet.\n"),
                ("changelog.d/bad-kind.md", b"### Foo (WP-1)\n\n- Bad kind.\n"),
                (
                    "changelog.d/stray-unreleased.md",
                    b"## [Unreleased]\n\n### Added (WP-1)\n\n- Stray.\n",
                ),
                ("changelog.d/no-blank.md", b"### Added (WP-1)\n- Missing blank.\n"),
                ("changelog.d/non-bullet.md", b"### Added (WP-1)\n\nPlain prose line.\n"),
                (
                    "changelog.d/conflict.md",
                    b"### Added (WP-1)\n\n<<<<<<< HEAD\n- A\n=======\n- B\n>>>>>>> main\n",
                ),
                ("changelog.d/non-utf8.md", &[0xff, 0xfe, b'\n']),
                ("changelog.d/stray.txt", b"### Added\n\n- Wrong ext.\n"),
                ("changelog.d/.hidden.md", b"### Added\n\n- Hidden.\n"),
                ("changelog.d/bad name.md", b"### Added\n\n- Space in name.\n"),
                ("changelog.d/sub/nested.md", b"### Added\n\n- Nested.\n"),
                ("changelog.d/empty-section.md", b"### Added (WP-1)\n"),
                ("changelog.d/bad-tag.md", b"### Added (WP-1\n\n- Unclosed paren.\n"),
                ("changelog.d/double-blank.md", b"### Added (WP-1)\n\n\n- Double blank.\n"),
                ("changelog.d/crlf.md", b"### Added (WP-1)\r\n\r\n- Windows newline.\r\n"),
                ("changelog.d/leading-blank.md", b"\n### Added (WP-1)\n\n- Leading blank.\n"),
                ("changelog.d/trailing-blank.md", b"### Added (WP-1)\n\n- Trailing blank.\n\n"),
                (
                    "changelog.d/no-blank-between.md",
                    b"### Added (WP-1)\n\n- One.\n### Fixed (WP-1)\n\n- Two.\n",
                ),
                ("changelog.d/indent-first.md", b"### Added (WP-1)\n\n  continuation first.\n"),
                ("changelog.d/empty-bullet.md", b"### Added (WP-1)\n\n-   \n"),
            ],
        );

        let problems = check(&dir).unwrap_err();
        let expect = |file: &str, substr: &str| {
            assert!(
                problems.iter().any(|p| p.contains(file) && p.contains(substr)),
                "expected problem matching ({file}, {substr}), got:\n{problems:#?}"
            );
        };
        expect("empty.md:1:", "fragment is empty");
        expect("no-heading.md:1:", "expected `### <Kind>` section heading");
        expect("bad-kind.md:1:", "unknown heading kind `Foo`");
        expect("stray-unreleased.md:1:", "unexpected heading `## [Unreleased]`");
        expect("no-blank.md:2:", "missing blank line after heading");
        expect("non-bullet.md:3:", "expected a `- ` bullet item");
        expect("conflict.md:3:", "contains git conflict marker");
        expect("non-utf8.md:", "not valid UTF-8");
        expect("stray.txt:", "must end in `.md`");
        expect(".hidden.md:", "hidden files are not allowed");
        expect("bad name.md:", "invalid fragment filename");
        expect("changelog.d/sub:", "subdirectories are not allowed");
        expect("empty-section.md:1:", "has no bullets");
        expect("bad-tag.md:1:", "invalid heading tag");
        expect("double-blank.md:3:", "consecutive blank lines");
        expect("crlf.md:1:", "CRLF");
        expect("leading-blank.md:1:", "unexpected leading blank line");
        expect("trailing-blank.md:4:", "unexpected trailing blank line");
        expect("no-blank-between.md:4:", "missing blank line before heading");
        expect("indent-first.md:3:", "indented continuation line before any");
        expect("empty-bullet.md:3:", "empty bullet item");

        // fold and preview must also refuse without mutating anything.
        assert!(preview(&dir).is_err());
        assert!(fold(&dir).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), BASE_CHANGELOG);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn check_rejects_missing_or_duplicate_unreleased_anchor() {
        let missing = tree("missing-anchor", &[("CHANGELOG.md", b"# Changelog\n\n## [1.4.0]\n")]);
        let errs = check(&missing).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("missing `## [Unreleased]`")), "{errs:#?}");
        std::fs::remove_dir_all(&missing).unwrap();

        let dup = tree(
            "dup-anchor",
            &[("CHANGELOG.md", b"# Changelog\n\n## [Unreleased]\n\n## [Unreleased]\n")],
        );
        let errs = check(&dup).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("duplicate `## [Unreleased]`")), "{errs:#?}");
        std::fs::remove_dir_all(&dup).unwrap();
    }

    #[test]
    fn cli_argument_parsing() {
        let p = |v: &[&str]| parse_args(v.iter().map(|s| (*s).to_owned()));
        assert_eq!(p(&[]), Ok(Some(Mode::Write)));
        assert_eq!(p(&["--write"]), Ok(Some(Mode::Write)));
        assert_eq!(p(&["--check"]), Ok(Some(Mode::Check)));
        assert_eq!(p(&["--preview"]), Ok(Some(Mode::Preview)));
        assert_eq!(p(&["-h"]), Ok(None));
        assert_eq!(p(&["--help"]), Ok(None));
        assert!(p(&["--check", "--preview"]).is_err());
        assert!(p(&["--write", "--check"]).is_err());
        assert!(p(&["--bogus"]).is_err());
    }

    #[test]
    fn folds_real_1379_1382_1384_entries_losslessly() {
        let base = "\
# Changelog

All notable changes to kiln are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and kiln adheres to [Semantic Versioning](https://semver.org/). What a
version number promises is in [docs/STABILITY.md](docs/STABILITY.md).

## [Unreleased]

### Fixed (WP-4728)

- Read the process command line via `std::env::args_os()` in `kiln_driver`
  entry and crash-hook paths instead of panicking in `std::env::args()` on
  non-UTF-8 bytes.
";
        let pr_1379 = "\
### Changed (WP-4727)

- Derive `kiln_ast::written_refs::SPEC_UNKEYED_MASK` by folding
  `SpecUnkeyedKind::ALL` in a `const` loop, add exhaustive
  `SpecUnkeyedKind::index` and `SpecUnkeyedKind::bit` methods with a
  compile-time assertion checking that `ALL` matches `index` densely with
  distinct power-of-two bits, and verify that all `SpecRef::unkeyed`
  writers stay within `SPEC_UNKEYED_MASK` and round-trip losslessly across
  PCH snapshots and native BMI declaration images (no format change).
";
        let pr_1382 = "\
### Added (WP-4729)

- Extend `-fclang-compat=<major>` program-name inference to target-prefixed
  versioned clang driver names (`<triple>-clang-NN`, `<triple>-clang++-NN`,
  `<triple>-clang-cpp-NN`, `<triple>-clang-c++-NN`, `<triple>-clang-g++-NN`,
  with optional `.exe`), clang's `clang-c++-NN` and `clang-g++-NN` driver
  suffixes, and the dependency scanner aliases `[<triple>-]clang-scan-deps-NN`
  (applying compat `NN` to entries with unversioned compilers when no
  explicit `-fclang-compat=` is present, without overriding versioned clang
  compilers or explicit `-fclang-compat=` flags; unsupported majors silently
  keep `22`; spec/driver.md, spec/modules.md §11.9).
";
        let pr_1384 = "\
### Fixed (WP-4708)

- Certify in-place namespace-declarator and whole-opening renames inside braced
  `extern \"C++\" { }` blocks (`[dcl.link]/4`) across `respell_out_of_line_in_place`,
  `respell_namespace_declarator_in_place`, `respell_member_declarator_in_place`,
  `RequalSession::with_retained_openings`, and whole-opening `with_split_segments`,
  while keeping cut-under-linkage-block refusals (WP-4710) and `extern \"C\"` /
  `export` refusals intact (`spec/ast.md`).
- Certify in-place namespace-declarator edits for non-template functions also
  declared (or sibling overloads defined) as unqualified non-member `friend`s
  inside non-local classes and class templates carried by the selected openings
  (`[class.friend]`, `[namespace.memdef]/2-3`), while refusing hidden-friend-only
  definitions, qualified friends, friends in unmoved/split/out-of-line/local/
  `extern \"C\"` classes, and templates (`UnsupportedForm`).
";
        let dir = tree(
            "real-prs",
            &[
                ("CHANGELOG.md", base.as_bytes()),
                ("changelog.d/README.md", b"# Readme\n"),
                ("changelog.d/wp-4727.md", pr_1379.as_bytes()),
                ("changelog.d/wp-4729.md", pr_1382.as_bytes()),
                ("changelog.d/wp-4708.md", pr_1384.as_bytes()),
            ],
        );

        let expected = format!(
            "# Changelog\n\n\
             All notable changes to kiln are documented in this file.\n\n\
             The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),\n\
             and kiln adheres to [Semantic Versioning](https://semver.org/). What a\n\
             version number promises is in [docs/STABILITY.md](docs/STABILITY.md).\n\n\
             ## [Unreleased]\n\n\
             {pr_1382}\n\
             {pr_1379}\n\
             {pr_1384}\n\
             ### Fixed (WP-4728)\n\n\
             - Read the process command line via `std::env::args_os()` in `kiln_driver`\n  \
               entry and crash-hook paths instead of panicking in `std::env::args()` on\n  \
               non-UTF-8 bytes.\n"
        );
        assert_eq!(check(&dir), Ok(()));
        assert_eq!(preview(&dir).unwrap(), expected);
        assert_eq!(fold(&dir).unwrap(), FoldSummary { fragments: 3, sections: 3 });
        assert_eq!(std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(), expected);
        assert!(dir.join("changelog.d/README.md").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn repo_checkout_passes_check() {
        let root = crate::util::repo_root();
        assert_eq!(check(&root), Ok(()));
    }
}
