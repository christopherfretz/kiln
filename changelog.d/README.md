# Changelog fragments

New changelog entries live in `changelog.d/<slug>.md`, one file per pull
request, rather than editing `CHANGELOG.md` directly. Because each pull request
adds its own file, parallel pull requests never conflict on `CHANGELOG.md`.

At release time, `cargo xtask changelog` folds every fragment under
`## [Unreleased]` in `CHANGELOG.md` and deletes the folded fragment files
(`README.md` is always kept).

## Naming rules

- Place fragments directly in `changelog.d/` (no subdirectories, no hidden
  files).
- Filenames must start with an ASCII letter or digit, use only ASCII
  alphanumerics, `-`, or `_`, and end in `.md` (for example, `wp-4737.md` or
  `fix-driver-utf8.md`).
- **Multiple PRs for one WP:** when more than one pull request touches the same
  work package (for example, `WP-4670` split across PR1..PR4), give each PR a
  distinct suffix such as `wp-4670-pr4.md` or `wp-4670-deduce.md` so parallel
  or sequential PRs never collide on filename.
- `README.md` is ignored by validation and preserved on fold.

## Fragment format

Write the entry exactly as it should appear under `## [Unreleased]` (or under a
release section when folded with `--into <version>`): one or more Keep a
Changelog `### <Kind>` headings (with optional space-separated parenthesized
tags such as `(WP-4737)`, `(WP-4711, WP-4715)`, or `(performance) (WP-3802)`),
each followed by a single blank line, optional prose lead-in paragraph(s)
separated by a blank line, and one or more `- ` bullet items (with optional
2-space-indented continuation lines).

Allowed `<Kind>` values (Keep a Changelog canonical order):
`Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`, `Security`.

Do **not** include a `## [Unreleased]` heading (or any `#`, `##`, or `####`
heading) inside a fragment, and use LF line endings with no trailing blank
lines.

### Example

```markdown
### Added (WP-4737)

- Add `changelog.d/` per-PR fragments and `cargo xtask changelog` so parallel
  pull requests never conflict on `CHANGELOG.md`.
```

A single fragment may contain multiple sections separated by a single blank
line (for example, both `### Added (WP-4703)` and `### Changed (WP-4703)`).

## Commands

```sh
cargo xtask changelog --check                  # validate all fragments and CHANGELOG.md anchor (run by CI)
cargo xtask changelog --check --expect-empty   # pre-tag check: fail if any fragment remains (standalone --expect-empty implies --check)
cargo xtask changelog --preview                # print the resulting CHANGELOG.md to stdout without modifying disk
cargo xtask changelog                          # fold fragments under ## [Unreleased] and delete folded files (--write alias)
cargo xtask changelog --preview --into 1.5.1   # preview folding into ## [1.5.1] / ## [1.5.1] - <date>
cargo xtask changelog --into 1.5.1             # fold fragments into ## [1.5.1] (late RC fix or patch release) and delete folded files
```

`cargo xtask ci --step lints` runs `cargo xtask changelog --check`, which also
rejects any fragment whose section already appears verbatim in `CHANGELOG.md`
(catching leftover fragments after a cherry-picked fix is folded on a patch
release branch and merged forward into `main`).

When folding, sections are ordered deterministically by:
1. Keep a Changelog heading kind (`Added`, `Changed`, `Deprecated`, `Removed`,
   `Fixed`, `Security`).
2. First `WP-<num>` number in the heading tags, ascending (unnumbered headings
   sort after numbered headings of the same kind).
3. Fragment filename, ascending, then original section order within the file.

Each fragment's heading, optional lead-in prose, and bullet text is preserved
byte-for-byte with a single blank line between sections, inserted directly
below `## [Unreleased]` (or `## [<version>]` with `--into <version>`) ahead of
any existing entries in that section. If `changelog.d/` contains no fragments
(only `README.md`), folding is a clean no-op.

## Transition

In-flight pull requests that still edit `CHANGELOG.md` directly remain accepted
by `cargo xtask ci --step lints` until the next release. New pull requests
should add a `changelog.d/<slug>.md` fragment instead.
