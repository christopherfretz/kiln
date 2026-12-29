//! What one parse through the library entry ([`kiln_driver::front_end`])
//! costs per recording option, with the CLI driver's precompiled-header and
//! `import std` paths as the reference for what the entry gives up
//! (WP-5446; the contract is spec/bench.md "Entry cost").
//!
//! `kiln-entry-cost run <list> --kiln <kiln>` reads a command list (the
//! format is in [`USAGE`]), prepares each unit unmeasured (the files it
//! reads, its precompiled headers, its module caches), then measures every
//! row of every unit in rounds: each measurement is one process under GNU
//! `time` (wall clock from this process, CPU from `%U + %S`, peak RSS from
//! `%M`), and a row's figure is the median of its rounds. An entry row's
//! process is this program again (`one`), which parses once (twice for the
//! two-parse row) and prints what the options recorded.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::outcome::{OutcomeMap, UnitOutcome, UnknownReason, unit_outcome};
use kiln_driver::{MovedDeclarations, SharedWriter, UsingDirectiveWitnessIndex, decl_identity_key};
use kiln_pp::PpRecordScope;
use kiln_source::{FileId, FileOrigin, Loc, Overlay};

mod prefix;

const USAGE: &str = "\
usage: kiln-entry-cost run <list> --kiln <kiln> [--runs N] [--scratch <dir>]
                           [--only <unit,...>] [--rows <row,...>]
       kiln-entry-cost one <list> <unit> <row> --scratch <dir>   (one measured process)
       kiln-entry-cost digest <list> --scratch <dir> [--only <unit,...>] [--text <dir>]
                           [--no-layout] [--more]
       kiln-entry-cost digest-file <file> [--text <path>] [--no-layout] [--more] [-- <word>...]
                           (digests of the written-reference key table and the
                           declaration-extent table under the `all` row's options;
                           --no-layout: the `all-no-layout` row's; --more: also the
                           rows, the pp record, the lookup log and the
                           using-directive witnesses)

The list holds one block per unit; paths are relative to the list's directory:
  unit <name>
  dir <directory>        the unit's working directory (default: the list's)
  argv0 <name>           the program name the entry and the CLI see (default kiln++)
  edit <header>          the header the overlay rows edit (a comment appended)
  prefix                 measure the CLI with a PCH of the unit's leading #include block
  std                    the unit imports std: measure the module cache rows
  cmd <word>...          the -fsyntax-only command line after the program name,
                         split at white space; its last word is the input

<kiln> is the release `kiln` executable of the same checkout. Results go to
<scratch>/samples.tsv (every measurement) and <scratch>/table.md (medians).
";

/// One unit of the command list.
#[derive(Clone, Debug)]
struct Unit {
    name: String,
    dir: PathBuf,
    argv0: String,
    edit: Option<PathBuf>,
    prefix: bool,
    std: bool,
    words: Vec<String>,
}

impl Unit {
    /// The main input (the last word), absolute.
    fn input(&self) -> PathBuf {
        self.dir.join(self.words.last().map_or("", String::as_str))
    }

    /// The command line with `extra` before the input.
    fn with(&self, extra: &[String]) -> Vec<String> {
        let (input, flags) = self.words.split_last().expect("a unit has a command");
        let mut w = flags.to_vec();
        w.extend_from_slice(extra);
        w.push(input.clone());
        w
    }

    /// This unit's scratch directory.
    fn scratch(&self, root: &Path) -> PathBuf {
        root.join("units").join(&self.name)
    }
}

fn read_list(path: &Path) -> Result<Vec<Unit>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let base = std::fs::canonicalize(&base).unwrap_or(base);
    let mut units: Vec<Unit> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        if key == "unit" {
            units.push(Unit {
                name: rest.to_owned(),
                dir: base.clone(),
                argv0: "kiln++".to_owned(),
                edit: None,
                prefix: false,
                std: false,
                words: Vec::new(),
            });
            continue;
        }
        let Some(u) = units.last_mut() else {
            return Err(format!("{}:{}: `{key}` before any `unit`", path.display(), n + 1));
        };
        match key {
            "dir" => u.dir = base.join(rest),
            "argv0" => rest.clone_into(&mut u.argv0),
            "edit" => u.edit = Some(base.join(rest)),
            "prefix" => u.prefix = true,
            "std" => u.std = true,
            "cmd" => u.words = rest.split_whitespace().map(str::to_owned).collect(),
            _ => return Err(format!("{}:{}: unknown key `{key}`", path.display(), n + 1)),
        }
    }
    for u in &units {
        if u.words.is_empty() {
            return Err(format!("unit {}: no `cmd`", u.name));
        }
    }
    Ok(units)
}

/// A row: one configuration of the entry, or one reference command of the
/// CLI driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    /// No recording option.
    Plain,
    /// No recording option, then the outcome digest of the unit under the
    /// identity map ([`unit_outcome`]).
    Outcome,
    /// `written_refs`.
    Refs,
    /// `written_refs` + `written_ref_keys`: the pre-image map pass.
    MapPass,
    /// `written_refs` + `decl_extents` (WP-5452's split).
    RefsExtents,
    /// `pp_record`, scope `Structure`.
    PpStructure,
    /// `pp_record`, scope `Full`.
    PpFull,
    /// `record_lookups`.
    Lookups,
    /// `written_refs` + `pp_record` (`Full`) + `record_lookups`: the
    /// three options without keys and extents.
    RefsPpLookups,
    /// [`Row::RefsPpLookups`] + `written_ref_keys`: the judging parse
    /// without extents (WP-5452's split).
    RefsPpLookupsKeys,
    /// [`Row::RefsPpLookups`] + `decl_extents`: the judging parse without
    /// keys (WP-5452's split).
    RefsPpLookupsExtents,
    /// The judging parse's options: `written_refs` + `written_ref_keys` +
    /// `decl_extents` + `pp_record` (`Full`) + `record_lookups`.
    All,
    /// [`Row::All`] with the namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457): the judging set
    /// without the layout only the namespace views read.
    AllNoLayout,
    /// [`Row::All`] with an overlay replacing the edited header (its bytes
    /// read before the parse).
    AllOverlay,
    /// [`Row::All`] with a lazy loader registered for every file the unit
    /// reads except its input (the edited header's yields the edit).
    AllLazy,
    /// [`Row::AllOverlay`], then the files that parse read from disk read
    /// into a second overlay with the edit, and [`Row::All`] parsed again
    /// over it: what a caller does today when the unit read files it had
    /// not loaded.
    AllTwoParse,
    /// The entry, no option, over a module cache seeded with an entry for
    /// this program's key (`std` units).
    SeededPlain,
    /// The entry, `written_refs`, over a module cache seeded with a
    /// written-reference entry for this program's key (`std` units).
    SeededRefs,
    /// The CLI driver, the unit's command.
    CliPlain,
    /// The CLI driver with `-fkiln-written-refs`.
    CliRefs,
    /// The CLI driver with `-include <prefix>` (`prefix` units).
    CliInclude,
    /// The CLI driver with `-include-pch` of the prefix (`prefix` units).
    CliPch,
    /// [`Row::CliInclude`] with `-fkiln-written-refs`.
    CliIncludeRefs,
    /// [`Row::CliPch`] with `-fkiln-written-refs`, the PCH built with it.
    CliPchRefs,
}

const ROWS: [(Row, &str); 24] = [
    (Row::Plain, "plain"),
    (Row::Outcome, "outcome"),
    (Row::Refs, "refs"),
    (Row::MapPass, "map-pass"),
    (Row::RefsExtents, "refs+extents"),
    (Row::PpStructure, "pp-structure"),
    (Row::PpFull, "pp-full"),
    (Row::Lookups, "lookups"),
    (Row::RefsPpLookups, "refs+pp+lookups"),
    (Row::RefsPpLookupsKeys, "refs+pp+lookups+keys"),
    (Row::RefsPpLookupsExtents, "refs+pp+lookups+extents"),
    (Row::All, "all"),
    (Row::AllNoLayout, "all-no-layout"),
    (Row::AllOverlay, "all+overlay"),
    (Row::AllLazy, "all+lazy"),
    (Row::AllTwoParse, "all+2parse"),
    (Row::SeededPlain, "std-seeded"),
    (Row::SeededRefs, "std-seeded+refs"),
    (Row::CliPlain, "cli"),
    (Row::CliRefs, "cli+refs"),
    (Row::CliInclude, "cli-include"),
    (Row::CliPch, "cli-pch"),
    (Row::CliIncludeRefs, "cli-include+refs"),
    (Row::CliPchRefs, "cli-pch+refs"),
];

impl Row {
    fn name(self) -> &'static str {
        ROWS.iter().find(|(r, _)| *r == self).map(|(_, n)| *n).unwrap_or_default()
    }

    fn parse(s: &str) -> Option<Row> {
        ROWS.iter().find(|(_, n)| *n == s).map(|(r, _)| *r)
    }

    fn is_cli(self) -> bool {
        self >= Row::CliPlain
    }

    /// The rows of `u`, in table order.
    fn of(u: &Unit) -> Vec<Row> {
        ROWS.iter()
            .map(|(r, _)| *r)
            .filter(|r| match r {
                Row::SeededPlain | Row::SeededRefs => u.std,
                Row::AllOverlay | Row::AllLazy | Row::AllTwoParse => u.edit.is_some(),
                Row::CliInclude | Row::CliPch | Row::CliIncludeRefs | Row::CliPchRefs => u.prefix,
                _ => true,
            })
            .collect()
    }

    /// The entry options of this row: the recording options (the overlay
    /// is the caller's).
    fn options(self) -> FrontEndOptions {
        // (written_refs, written_ref_keys, decl_extents, pp_record, record_lookups)
        let (refs, keys, extents, record, lookups) = match self {
            Row::Refs | Row::SeededRefs => (true, false, false, None, false),
            Row::MapPass => (true, true, false, None, false),
            Row::RefsExtents => (true, false, true, None, false),
            Row::PpStructure => (false, false, false, Some(PpRecordScope::Structure), false),
            Row::PpFull => (false, false, false, Some(PpRecordScope::Full), false),
            Row::Lookups => (false, false, false, None, true),
            Row::RefsPpLookups => (true, false, false, Some(PpRecordScope::Full), true),
            Row::RefsPpLookupsKeys => (true, true, false, Some(PpRecordScope::Full), true),
            Row::RefsPpLookupsExtents => (true, false, true, Some(PpRecordScope::Full), true),
            Row::All | Row::AllNoLayout | Row::AllOverlay | Row::AllLazy | Row::AllTwoParse => {
                (true, true, true, Some(PpRecordScope::Full), true)
            }
            _ => (false, false, false, None, false),
        };
        let mut o = FrontEndOptions::default();
        o.written_refs = refs;
        o.written_ref_keys = keys;
        o.decl_extents = extents;
        if let Some(scope) = record {
            o.pp_record = true;
            o.pp_record_scope = scope;
        }
        o.record_lookups = lookups;
        o.ns_layout = self != Row::AllNoLayout;
        o
    }

    /// The module cache a `std` unit's row reads, under the unit's scratch.
    fn std_cache(self) -> &'static str {
        match self {
            Row::SeededPlain => "cache-seed-plain",
            Row::SeededRefs => "cache-seed-refs",
            Row::CliRefs => "cache-cli-refs",
            _ => "cache-cli-plain",
        }
    }
}

/// The extra words of `row` for `u`, before the input.
fn extra_words(u: &Unit, row: Row, scratch: &Path) -> Vec<String> {
    let s = u.scratch(scratch);
    let mut w = Vec::new();
    if u.std {
        w.push(format!("-fmodules-cache-path={}", s.join(row.std_cache()).display()));
    }
    match row {
        Row::CliRefs | Row::CliIncludeRefs | Row::CliPchRefs => {
            w.push("-fkiln-written-refs".to_owned());
        }
        _ => {}
    }
    match row {
        Row::CliInclude | Row::CliIncludeRefs => {
            w.extend(["-include".to_owned(), s.join("prefix.h").display().to_string()]);
        }
        Row::CliPch => {
            w.extend(["-include-pch".to_owned(), s.join("prefix-plain.pch").display().to_string()]);
        }
        Row::CliPchRefs => {
            w.extend(["-include-pch".to_owned(), s.join("prefix-refs.pch").display().to_string()]);
        }
        _ => {}
    }
    w
}

/// What one parse recorded, as the measured process prints it.
#[derive(Default, Debug, Clone)]
struct Counts {
    /// Written-reference entries.
    rows: usize,
    /// Live per-specialization rows.
    spec_rows: usize,
    /// Declaration-extent rows.
    extents: usize,
    /// Macro expansions in the preprocessing record.
    exps: usize,
    /// Inclusions in the preprocessing record.
    incs: usize,
    /// Header lookups logged.
    lookups: usize,
    /// Files read (from disk or an overlay) and their bytes.
    files: usize,
    bytes: u64,
    /// Of those, files whose bytes came from the overlay.
    overlaid: usize,
    /// The outcome digest's counts ([`Row::Outcome`]).
    outcome: Option<OutcomeCounts>,
}

/// What one [`unit_outcome`] holds, and how long it took.
#[derive(Default, Debug, Clone)]
struct OutcomeCounts {
    ns: u128,
    /// Rows of the unit's entities, with and without a key.
    rows: usize,
    /// Of those, the rows the emitted code can depend on.
    live: usize,
    /// The live rows without a digest, by reason; `unit:<reason>` when the
    /// unit has no rows at all.
    unknown: BTreeMap<String, usize>,
    /// The size of [`UnitOutcome::to_bytes`].
    bytes: usize,
}

impl OutcomeCounts {
    fn of(o: &UnitOutcome) -> Self {
        let mut c = Self { bytes: o.to_bytes().len(), ..Self::default() };
        // One word each: a result line is split at white space.
        let word = |r: UnknownReason| r.to_string().replace(char::is_whitespace, "_");
        if let Some(r) = o.unknown {
            c.unknown.insert(format!("unit:{}", word(r)), 1);
        }
        for r in o.rows.values().chain(&o.unkeyed) {
            c.rows += 1;
            c.live += usize::from(r.live);
            if let Some(why) = r.state.unknown().filter(|_| r.live) {
                *c.unknown.entry(word(why)).or_default() += 1;
            }
        }
        c
    }

    /// `<reason>:<count>` of every reason, the most frequent first.
    fn reasons(&self) -> String {
        let mut v: Vec<(&String, &usize)> = self.unknown.iter().collect();
        v.sort_by_key(|&(r, n)| (std::cmp::Reverse(*n), r));
        let v: Vec<String> = v.iter().map(|(r, n)| format!("{r}:{n}")).collect();
        if v.is_empty() { "none".to_owned() } else { v.join(",") }
    }
}

fn counts(fe: &FrontEnd<'_, '_>) -> Counts {
    let mut c = Counts {
        rows: fe.ast.written_refs.len(),
        spec_rows: fe.ast.written_refs.specs().count(),
        extents: fe.ast.decl_extents.len(),
        exps: fe.pp.record().map_or(0, |r| r.exps().len()),
        incs: fe.pp.record().map_or(0, |r| r.incs().len()),
        lookups: fe.lookups.map_or(0, |l| l.lookups.len()),
        ..Counts::default()
    };
    for f in read_files(fe) {
        c.files += 1;
        c.bytes += u64::from(fe.sm.file_len(f).unwrap_or(0));
        if fe.sm.file_origin(f) == FileOrigin::Overlay {
            c.overlaid += 1;
        }
    }
    c
}

/// The files of the unit read from disk or an overlay.
fn read_files<'a>(fe: &'a FrontEnd<'_, '_>) -> impl Iterator<Item = FileId> + 'a {
    fe.sm.file_ids().filter(|&f| {
        fe.sm.is_loaded(f) && matches!(fe.sm.file_origin(f), FileOrigin::Disk | FileOrigin::Overlay)
    })
}

/// The edited header's bytes: the file with a comment line appended, so
/// that the parse is the same.
fn edited(path: &Path) -> Result<Arc<[u8]>, String> {
    let mut b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    b.extend_from_slice(b"\n// edited (entry-cost bench)\n");
    Ok(b.into())
}

/// One parse of `u`, then its outcome digest: the counts and the errors.
fn parse_and_digest(
    u: &Unit,
    words: &[String],
    opts: FrontEndOptions,
) -> Result<(Counts, u32), String> {
    let report = run_front_end(&u.argv0, words, opts, |fe| {
        let start = Instant::now();
        let o = unit_outcome(fe, OutcomeMap::Identity);
        let ns = start.elapsed().as_nanos();
        let mut c = counts(fe);
        c.outcome = Some(OutcomeCounts { ns, ..OutcomeCounts::of(&o) });
        c
    })
    .map_err(|e| e.to_string())?;
    let c = report.value.ok_or_else(|| {
        format!("{}: no parse: {:?}", u.name, report.first_error.map(|e| e.message))
    })?;
    Ok((c, report.errors))
}

/// `one`: parse the unit once with `row`'s options (twice for
/// [`Row::AllTwoParse`]) and print what it recorded.
fn one(args: &[String]) -> Result<(), String> {
    let [list, unit, row, flag, scratch] = args else {
        return Err(USAGE.to_owned());
    };
    if flag != "--scratch" {
        return Err(USAGE.to_owned());
    }
    let scratch = PathBuf::from(scratch);
    let units = read_list(Path::new(list))?;
    let u = units.iter().find(|u| &u.name == unit).ok_or_else(|| format!("no unit {unit}"))?;
    let row = Row::parse(row).filter(|r| !r.is_cli()).ok_or_else(|| format!("no row {row}"))?;
    let words = u.with(&extra_words(u, row, &scratch));
    let mut opts = row.options();
    opts.working_directory = Some(u.dir.clone());
    let mut out = BTreeMap::new();
    let start = Instant::now();
    let (c, errors) = match row {
        Row::AllOverlay | Row::AllTwoParse => {
            let edit = u.edit.as_ref().ok_or("no edit")?;
            let mut ov = Overlay::new();
            ov.replace(edit, edited(edit)?).map_err(|e| e.to_string())?;
            opts.overlay = Some(Arc::new(ov));
            let first = parse(u, &words, opts, row == Row::AllTwoParse)?;
            if row == Row::AllOverlay {
                (first.0, first.1)
            } else {
                // The caller loads what the first parse read from disk and
                // parses again over everything it now holds.
                let mut ov = Overlay::new();
                ov.replace(edit, edited(edit)?).map_err(|e| e.to_string())?;
                let mut loaded = 0usize;
                for p in &first.2 {
                    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    ov.replace(p, bytes.into()).map_err(|e| e.to_string())?;
                    loaded += 1;
                }
                out.insert("reloaded", loaded.to_string());
                let mut opts = row.options();
                opts.working_directory = Some(u.dir.clone());
                opts.overlay = Some(Arc::new(ov));
                let second = parse(u, &words, opts, false)?;
                (second.0, first.1 + second.1)
            }
        }
        Row::AllLazy => {
            let (ov, registered, fired) = lazy_overlay(u, &scratch)?;
            opts.overlay = Some(Arc::new(ov));
            let r = parse(u, &words, opts, false)?;
            out.insert("loaders", registered.to_string());
            out.insert("fired", fired.load(Ordering::Relaxed).to_string());
            (r.0, r.1)
        }
        Row::Outcome => parse_and_digest(u, &words, opts)?,
        _ => {
            let r = parse(u, &words, opts, false)?;
            (r.0, r.1)
        }
    };
    let parse_ns = start.elapsed().as_nanos();
    let mut line = String::from("RESULT");
    for (k, v) in [
        ("rows", c.rows.to_string()),
        ("spec_rows", c.spec_rows.to_string()),
        ("extents", c.extents.to_string()),
        ("exps", c.exps.to_string()),
        ("incs", c.incs.to_string()),
        ("lookups", c.lookups.to_string()),
        ("files", c.files.to_string()),
        ("bytes", c.bytes.to_string()),
        ("overlaid", c.overlaid.to_string()),
        ("errors", errors.to_string()),
        ("parse_ns", parse_ns.to_string()),
    ] {
        let _ = write!(line, " {k}={v}");
    }
    if let Some(o) = &c.outcome {
        let _ = write!(
            line,
            " outcome_ns={} outcome_rows={} outcome_live={} outcome_bytes={} outcome_unknown={}",
            o.ns,
            o.rows,
            o.live,
            o.bytes,
            o.reasons()
        );
    }
    for (k, v) in out {
        let _ = write!(line, " {k}={v}");
    }
    println!("{line}");
    Ok(())
}

/// The canonical text of a unit's written-reference key table and of its
/// declaration-extent table (WP-5452), for a byte-for-byte comparison of
/// two builds: every key in commit order with its rows in their order,
/// its root, its account and attempt fields and the side sets its rows
/// name, the per-specialization rows in their order, then the §18.6 dump
/// (with its `keys` blocks); the extent table as stored (every row, index
/// and side vector in its order), then the §19.7 dump.
fn tables_text(fe: &FrontEnd<'_, '_>) -> (String, String) {
    let w = &fe.ast.written_refs;
    let mut k = String::new();
    let _ = writeln!(
        k,
        "keys_on={} complete={} keys={} discard_marked={}",
        w.subst_keys_on(),
        w.subst_keys_complete(),
        w.subst_key_len(),
        w.subst_discard_marked_len()
    );
    for kind in kiln_ast::written_refs::SubstKind::ALL {
        let _ = writeln!(k, "not_completed {kind:?}={}", w.subst_not_completed(kind));
    }
    for (id, key) in w.subst_keys() {
        let _ = writeln!(k, "key {id:?} {key:?}");
        for r in w.subst_rows(id) {
            let _ = writeln!(
                k,
                "  row {r:?} adl={:?} names={:?} routes={:?} state={:?}",
                w.subst_adl_set(r),
                w.subst_lookup_names(r),
                w.subst_routes(r),
                w.subst_route_state(r)
            );
        }
        let _ = writeln!(k, "  root {:?}", w.subst_root(id));
        let fail = match w.subst_fail(id) {
            None => String::from("None"),
            Some(f) => format!(
                "Some(SubstFail {{ entry: {:?}, child: {}, reason: {} }})",
                f.entry,
                f.child,
                f.reason.spelling()
            ),
        };
        let _ = writeln!(
            k,
            "  foreign={} misses={} fail={fail} diverged={} region_decl={:?}",
            w.subst_foreign(id),
            w.subst_misses(id),
            w.subst_diverged(id),
            w.subst_region_decl_raw(id)
        );
        let _ = writeln!(k, "  delegations {:?}", w.subst_delegations(id));
        let _ = writeln!(k, "  not_reached {:?}", w.subst_not_reached(id));
        let _ = writeln!(k, "  after_failure {:?}", w.subst_after_failure(id));
        let _ = writeln!(k, "  reach_short {:?}", w.subst_reach_short(id));
        let _ = writeln!(k, "  outer_bound {:?}", w.subst_outer_bound(id));
        let _ = writeln!(
            k,
            "  discard {:?} more={}",
            w.subst_discard_marks(id),
            w.subst_discard_more(id)
        );
    }
    let _ = writeln!(k, "deduction_passed {:?}", w.deduction_passed_sorted());
    let _ = writeln!(k, "deduction_failed {:?}", w.deduction_failed_regions_sorted());
    for (id, r) in w.specs() {
        let _ = writeln!(k, "spec {id:?} {r:?}");
    }
    let _ = writeln!(k, "--- dump");
    k.push_str(&w.dump(fe.ast, fe.sm, fe.main_file));
    let mut e = format!("{:#?}\n--- dump\n", fe.ast.decl_extents);
    e.push_str(&fe.ast.decl_extents.dump(fe.ast, fe.sm, fe.main_file));
    (k, e)
}

/// FNV-1a, 64 bits: a digest for equality checks of [`tables_text`].
fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The text of the tables [`tables_text`] leaves out, for the twin of a
/// parse with and without the namespace layout (WP-5457): every
/// written-reference row as stored, the preprocessing record, the lookup
/// log, and the answers of a [`UsingDirectiveWitnessIndex`] for every
/// using-directive of the unit, its moved set every declaration whose
/// semantic parent is a named or unnamed namespace (not the unit's).
fn more_text(fe: &FrontEnd<'_, '_>) -> [String; 4] {
    let ast = fe.ast;
    let mut rows = String::new();
    for (id, row) in ast.written_refs.iter() {
        let _ = writeln!(rows, "{id:?} {row:?}");
    }
    let pp = pp_text(fe.pp.record());
    let lookups = format!("{:#?}", fe.lookups);
    let is_ns = |d: DeclId| ast.decls.get(d).kind() == DeclKind::Namespace;
    let moved: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| !is_ns(d) && ast.semantic_parent(d).is_some_and(|p| p != ast.tu && is_ns(p)))
        .collect();
    let mut index = UsingDirectiveWitnessIndex::new(ast, fe.sm, MovedDeclarations::Decls(&moved));
    let mut witness = format!("moved={}\n", moved.len());
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::UsingDirective {
            let _ = writeln!(witness, "{d:?} {:?}", index.query(d));
        }
    }
    [rows, pp, lookups, witness]
}

/// The preprocessing record's text for a comparison: its `Debug` text with
/// the address-keyed definition index (`by_ptr`, keyed by `Arc` address,
/// so different in every parse) replaced by the sorted indices it maps to.
fn pp_text(record: Option<&kiln_pp::PpRecord>) -> String {
    let full = format!("{record:#?}");
    let mut out = String::new();
    let mut held: Vec<u32> = Vec::new();
    let mut inside = false;
    for line in full.lines() {
        if !inside && line.trim_start() == "by_ptr: {" {
            inside = true;
            continue;
        }
        if inside {
            if line.trim_start().starts_with('}') {
                held.sort_unstable();
                let _ = writeln!(out, "by_ptr (indices) {held:?}");
                inside = false;
            } else if let Ok(n) = line.trim().trim_end_matches(',').parse::<u32>() {
                held.push(n);
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// What a digest line holds besides the key and extent tables.
#[derive(Clone, Copy, Debug, Default)]
struct DigestMode {
    /// Decline the namespace layout ([`Row::AllNoLayout`]).
    no_layout: bool,
    /// Also digest [`more_text`]'s tables (`rows=`, `pp=`, `lookups=`,
    /// `witness=` at the end of the line).
    more: bool,
}

/// One parse with the judging parse's options ([`Row::All`]): the digest
/// line of its two tables and, when `text` is set, the tables' text
/// written beside it (`<text>.keys`, `<text>.extents`).
#[cfg(test)]
fn digest_one(
    argv0: &str,
    words: &[String],
    dir: Option<&Path>,
    text: Option<&Path>,
) -> Result<String, String> {
    digest_with(argv0, words, dir, text, DigestMode::default())
}

/// The digest line of one parse under `mode`; with `more` and `text`, the further
/// tables go beside the others (`<text>.rows`, `.pp`, `.lookups`,
/// `.witness`).
fn digest_with(
    argv0: &str,
    words: &[String],
    dir: Option<&Path>,
    text: Option<&Path>,
    mode: DigestMode,
) -> Result<String, String> {
    let mut opts = if mode.no_layout { Row::AllNoLayout } else { Row::All }.options();
    opts.working_directory = dir.map(Path::to_path_buf);
    let report = run_front_end(argv0, words, opts, |fe| {
        let (k, e) = tables_text(fe);
        let extra = mode.more.then(|| more_text(fe));
        let o = OutcomeCounts::of(&unit_outcome(fe, OutcomeMap::Identity));
        let counts = format!(
            "keys_n={} subst_rows_n={} extents_n={} outcome_n={} live_n={} unknown={}",
            fe.ast.written_refs.subst_key_len(),
            fe.ast
                .written_refs
                .subst_keys()
                .map(|(id, _)| fe.ast.written_refs.subst_rows(id).len())
                .sum::<usize>(),
            fe.ast.decl_extents.len(),
            o.rows,
            o.live,
            o.reasons()
        );
        (k, e, counts, extra)
    })
    .map_err(|e| e.to_string())?;
    let errors = report.errors;
    let (k, e, counts, extra) = report
        .value
        .ok_or_else(|| format!("no parse: {:?}", report.first_error.map(|e| e.message)))?;
    let with = |t: &Path, ext: &str| PathBuf::from(format!("{}.{ext}", t.display()));
    if let Some(t) = text {
        std::fs::write(with(t, "keys"), &k).map_err(|e| e.to_string())?;
        std::fs::write(with(t, "extents"), &e).map_err(|e| e.to_string())?;
    }
    let mut line = format!(
        "keys={:016x} extents={:016x} {counts} errors={errors}",
        fnv64(k.as_bytes()),
        fnv64(e.as_bytes())
    );
    if let Some(extra) = extra {
        for (name, t) in ["rows", "pp", "lookups", "witness"].into_iter().zip(&extra) {
            let _ = write!(line, " {name}={:016x}", fnv64(t.as_bytes()));
            if let Some(p) = text {
                std::fs::write(with(p, name), t).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(line)
}

/// `digest <list> --scratch <dir> [--only <unit,...>] [--text <dir>]
/// [--no-layout] [--more]`: the digest line of every unit of the list (its
/// `all` row's command).
fn digest(args: &[String]) -> Result<(), String> {
    let mut list = None;
    let mut scratch = None;
    let mut only: Option<Vec<String>> = None;
    let mut text = None;
    let mut mode = DigestMode::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--no-layout" => mode.no_layout = true,
            "--more" => mode.more = true,
            "--scratch" => scratch = Some(PathBuf::from(value()?)),
            "--only" => only = Some(value()?.split(',').map(str::to_owned).collect()),
            "--text" => text = Some(PathBuf::from(value()?)),
            _ if list.is_none() && !a.starts_with('-') => list = Some(PathBuf::from(a)),
            _ => return Err(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    let list = list.ok_or(USAGE)?;
    let scratch = scratch.ok_or("--scratch <dir> is required")?;
    for u in read_list(&list)? {
        if only.as_ref().is_some_and(|o| !o.contains(&u.name)) {
            continue;
        }
        let words = u.with(&extra_words(&u, Row::All, &scratch));
        if let Some(t) = &text {
            std::fs::create_dir_all(t).map_err(|e| e.to_string())?;
        }
        let t = text.as_ref().map(|t| t.join(&u.name));
        let line = digest_with(&u.argv0, &words, Some(&u.dir), t.as_deref(), mode)?;
        println!("DIGEST {} {line}", u.name);
    }
    Ok(())
}

/// `digest-file <file> [--text <path>] [--no-layout] [--more] [--
/// <word>...]`: the digest line of `kiln++ <word>... <file>` (default
/// words `-std=c++26 -fsyntax-only`), in the current directory.
fn digest_file(args: &[String]) -> Result<(), String> {
    let (head, words) = match args.iter().position(|a| a == "--") {
        Some(i) => (&args[..i], args[i + 1..].to_vec()),
        None => (args, vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()]),
    };
    let mut file = None;
    let mut text = None;
    let mut mode = DigestMode::default();
    let mut it = head.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--text" => text = Some(PathBuf::from(it.next().ok_or("--text needs a value")?)),
            "--no-layout" => mode.no_layout = true,
            "--more" => mode.more = true,
            _ if file.is_none() && !a.starts_with('-') => file = Some(a.clone()),
            _ => return Err(USAGE.to_owned()),
        }
    }
    let file = file.ok_or(USAGE)?;
    let mut w = words;
    w.push(file.clone());
    println!("DIGEST {file} {}", digest_with("kiln++", &w, None, text.as_deref(), mode)?);
    Ok(())
}

/// An overlay with a lazy loader for every file `prepare` saw the unit
/// read except its input (the edited header's yields the edit): the
/// overlay, how many loaders it holds, and the count of those that ran.
fn lazy_overlay(u: &Unit, scratch: &Path) -> Result<(Overlay, usize, Arc<AtomicUsize>), String> {
    let edit = u.edit.as_ref().ok_or("no edit")?;
    let list = u.scratch(scratch).join("files.txt");
    let text = std::fs::read_to_string(&list)
        .map_err(|e| format!("{}: {e} (run `run` first)", list.display()))?;
    let fired = Arc::new(AtomicUsize::new(0));
    let mut ov = Overlay::new();
    let mut registered = 0usize;
    // `files.txt` holds canonical paths (`prepare`).
    let edit_key = std::fs::canonicalize(edit).map_err(|e| e.to_string())?;
    for line in text.lines().filter(|l| !l.is_empty()) {
        let path = PathBuf::from(line);
        let is_edit = path == edit_key;
        let fired = Arc::clone(&fired);
        let p = path.clone();
        ov.replace_with(
            &path,
            Box::new(move || {
                fired.fetch_add(1, Ordering::Relaxed);
                if is_edit {
                    edited(&p).map_err(std::io::Error::other)
                } else {
                    std::fs::read(&p).map(Into::into)
                }
            }),
        )
        .map_err(|e| format!("{line}: {e}"))?;
        registered += 1;
    }
    Ok((ov, registered, fired))
}

/// One entry parse: its counts, its error count and, when `disk` is set,
/// the files it read from disk (not from the overlay).
fn parse(
    u: &Unit,
    words: &[String],
    opts: FrontEndOptions,
    disk: bool,
) -> Result<(Counts, u32, Vec<PathBuf>), String> {
    let report = run_front_end(&u.argv0, words, opts, |fe| {
        let from_disk = if disk {
            read_files(fe)
                .filter(|&f| fe.sm.file_origin(f) == FileOrigin::Disk)
                .filter_map(|f| fe.sm.disk_path(f))
                .collect()
        } else {
            Vec::new()
        };
        (counts(fe), from_disk)
    })
    .map_err(|e| e.to_string())?;
    let (c, files) = report.value.ok_or_else(|| {
        format!("{}: no parse: {:?}", u.name, report.first_error.map(|e| e.message))
    })?;
    Ok((c, report.errors, files))
}

/// `prepare`: in a child process, the unit's files (for the lazy row) and
/// where its written references and expansions are, by file.
fn prepare_child(args: &[String]) -> Result<(), String> {
    let [list, unit, scratch] = args else {
        return Err(USAGE.to_owned());
    };
    let scratch = PathBuf::from(scratch);
    let units = read_list(Path::new(list))?;
    let u = units.iter().find(|u| &u.name == unit).ok_or_else(|| format!("no unit {unit}"))?;
    let mut opts = Row::All.options();
    opts.working_directory = Some(u.dir.clone());
    let words = u.with(&extra_words(u, Row::All, &scratch));
    let input = std::fs::canonicalize(u.input()).map_err(|e| e.to_string())?;
    let edit = u.edit.as_ref().and_then(|e| std::fs::canonicalize(e).ok());
    let report = run_front_end(&u.argv0, &words, opts, |fe| {
        // The group of each file: 0 the input, 1 the edited header, 2 the rest.
        let mut group: BTreeMap<FileId, usize> = BTreeMap::new();
        let mut files = Vec::new();
        let mut bytes = [0u64; 3];
        let mut nfiles = [0usize; 3];
        for f in read_files(fe) {
            let p = fe.sm.disk_path(f).and_then(|p| std::fs::canonicalize(p).ok());
            let g = if p.as_ref() == Some(&input) {
                0
            } else if p.is_some() && p == edit {
                1
            } else {
                2
            };
            if g != 0
                && let Some(p) = &p
            {
                files.push(p.display().to_string());
            }
            group.insert(f, g);
            bytes[g] += u64::from(fe.sm.file_len(f).unwrap_or(0));
            nfiles[g] += 1;
        }
        let of = |loc: Loc| {
            fe.sm
                .offset_of(fe.sm.spelling_loc(loc))
                .and_then(|(f, _)| group.get(&f).copied())
                .unwrap_or(2)
        };
        let mut rows = [0usize; 3];
        for (_, r) in fe.ast.written_refs.iter() {
            rows[of(r.range.lo)] += 1;
        }
        let mut exps = [0usize; 3];
        for e in fe.pp.record().map(kiln_pp::PpRecord::exps).unwrap_or_default() {
            exps[of(e.name)] += 1;
        }
        files.sort();
        files.dedup();
        (files, nfiles, bytes, rows, exps)
    })
    .map_err(|e| e.to_string())?;
    let (files, nfiles, bytes, rows, exps) = report
        .value
        .ok_or_else(|| format!("{unit}: no parse: {:?}", report.first_error.map(|e| e.message)))?;
    let dir = u.scratch(&scratch);
    std::fs::write(dir.join("files.txt"), files.join("\n") + "\n").map_err(|e| e.to_string())?;
    let mut line = format!("DETAIL errors={}", report.errors);
    for (k, v) in [("files", nfiles.map(|n| n as u64)), ("bytes", bytes)] {
        let _ = write!(line, " {k}={},{},{}", v[0], v[1], v[2]);
    }
    for (k, v) in [("rows", rows), ("exps", exps)] {
        let _ = write!(line, " {k}={},{},{}", v[0], v[1], v[2]);
    }
    println!("{line}");
    Ok(())
}

/// `outcome-detail`: in a child process and not measured, what the
/// `outcome` row leaves out: the time to encode the identity key of every
/// entity the unit's outcome names, once each. The outcome also encodes
/// the types it meets and maps the names, so its own share is higher.
fn outcome_detail(args: &[String]) -> Result<(), String> {
    let [list, unit, scratch] = args else {
        return Err(USAGE.to_owned());
    };
    let units = read_list(Path::new(list))?;
    let u = units.iter().find(|u| &u.name == unit).ok_or_else(|| format!("no unit {unit}"))?;
    let words = u.with(&extra_words(u, Row::Outcome, Path::new(scratch)));
    let mut opts = Row::Outcome.options();
    opts.working_directory = Some(u.dir.clone());
    let report = run_front_end(&u.argv0, &words, opts, |fe| {
        let start = Instant::now();
        let o = unit_outcome(fe, OutcomeMap::Identity);
        let outcome = start.elapsed();
        let (mut keys, mut bytes) = (0usize, 0usize);
        let start = Instant::now();
        for &d in o.entities.keys() {
            if let Some(k) = decl_identity_key(fe.ast, fe.sm, d, None) {
                keys += 1;
                bytes += k.len();
            }
        }
        let time = start.elapsed();
        format!(
            "entities={} keys={keys} key_bytes={bytes} key_ns={} outcome_ns={}",
            o.entities.len(),
            time.as_nanos(),
            outcome.as_nanos()
        )
    })
    .map_err(|e| e.to_string())?;
    println!("OUTCOME {}", report.value.ok_or_else(|| format!("{}: no parse", u.name))?);
    Ok(())
}

/// `std-key`: the directory this program's entry looks in for `std` in
/// the cache of `row` (from `-v`'s remark), printed.
fn std_key_child(args: &[String]) -> Result<(), String> {
    let [list, unit, row, scratch] = args else {
        return Err(USAGE.to_owned());
    };
    let scratch = PathBuf::from(scratch);
    let units = read_list(Path::new(list))?;
    let u = units.iter().find(|u| &u.name == unit).ok_or_else(|| format!("no unit {unit}"))?;
    let row = Row::parse(row).ok_or_else(|| format!("no row {row}"))?;
    let mut words = vec!["-v".to_owned()];
    words.extend(u.with(&extra_words(u, row, &scratch)));
    let buf = Buffer::default();
    let mut opts = row.options();
    opts.working_directory = Some(u.dir.clone());
    opts.stderr = Some(SharedWriter::new(buf.clone()));
    run_front_end(&u.argv0, &words, opts, |_| ()).map_err(|e| e.to_string())?;
    let text = buf.text();
    for l in text.lines() {
        if let Some(rest) = l.split_once("module cache: ").map(|(_, r)| r) {
            println!("REMARK {rest}");
        }
    }
    Ok(())
}

/// A shared in-memory writer for the entry's `stderr`.
#[derive(Clone, Default)]
struct Buffer(Arc<std::sync::Mutex<Vec<u8>>>);

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
            .into_owned()
    }
}

impl std::io::Write for Buffer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One measurement.
#[derive(Clone, Debug, Default)]
struct Sample {
    wall_ms: f64,
    cpu_ms: f64,
    rss_kib: f64,
    ok: bool,
    fields: BTreeMap<String, String>,
}

/// The timings among the fields a run prints.
const TIMINGS: [&str; 2] = ["parse_ns", "outcome_ns"];

/// Whether a row's runs recorded different counts: every field a run
/// printed except [`TIMINGS`].
fn counts_differ(runs: &[Sample]) -> bool {
    fn counts(s: &Sample) -> Vec<(&String, &String)> {
        s.fields.iter().filter(|(k, _)| !TIMINGS.contains(&k.as_str())).collect()
    }
    runs.iter().skip(1).any(|s| counts(s) != counts(&runs[0]))
}

/// Runs `program args` in `dir` under GNU `time`, one process.
fn measure(program: &Path, args: &[String], dir: &Path, time_file: &Path) -> Sample {
    let start = Instant::now();
    let out = Command::new("/usr/bin/time")
        .arg("-f")
        .arg("%U %S %M")
        .arg("-o")
        .arg(time_file)
        .arg(program)
        .args(args)
        .current_dir(dir)
        .output();
    let wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let mut s = Sample { wall_ms, ..Sample::default() };
    let Ok(out) = out else { return s };
    s.ok = out.status.success();
    if !s.ok {
        eprintln!(
            "  failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).lines().take(5).collect::<Vec<_>>().join(" | ")
        );
    }
    let t = std::fs::read_to_string(time_file).unwrap_or_default();
    // A failing child makes `time` print "Command exited with ..." first.
    if let Some(last) = t.lines().last() {
        let v: Vec<&str> = last.split_whitespace().collect();
        if let [u, sy, m] = v[..] {
            s.cpu_ms = (u.parse::<f64>().unwrap_or(0.0) + sy.parse::<f64>().unwrap_or(0.0)) * 1e3;
            s.rss_kib = m.parse().unwrap_or(0.0);
        }
    }
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(rest) = l.strip_prefix("RESULT ") {
            for kv in rest.split_whitespace() {
                if let Some((k, v)) = kv.split_once('=') {
                    s.fields.insert(k.to_owned(), v.to_owned());
                }
            }
        }
    }
    s
}

/// The unit's leading `#include` lines at conditional depth 0: the prefix
/// a PCH of the unit would hold.
fn leading_includes(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_comment = false;
    for line in text.lines() {
        let t = line.trim();
        if in_comment {
            in_comment = !t.contains("*/");
            continue;
        }
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        if t.starts_with("/*") {
            in_comment = !t.contains("*/");
            continue;
        }
        let Some(d) = t.strip_prefix('#') else { break };
        let d = d.trim_start();
        if d.starts_with("if") {
            depth += 1;
        } else if d.starts_with("endif") {
            depth = depth.saturating_sub(1);
        } else if d.starts_with("include") && depth == 0 {
            out.push(t);
        }
    }
    out
}

/// The 1-, 5- and 15-minute load averages.
fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// How many `rustc` processes this machine (container) shows.
fn rustc_count() -> usize {
    std::fs::read_dir("/proc").map_or(0, |d| {
        d.filter_map(Result::ok)
            .filter(|e| {
                std::fs::read_to_string(e.path().join("comm"))
                    .is_ok_and(|c| c.trim_end() == "rustc")
            })
            .count()
    })
}

/// Waits until no `rustc` runs, so that no build competes with a batch.
fn wait_for_quiet() {
    let mut said = false;
    while rustc_count() > 0 {
        if !said {
            eprintln!("waiting: a rustc is running");
            said = true;
        }
        std::thread::sleep(std::time::Duration::from_secs(10));
    }
}

fn run_child(exe: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(exe).args(args).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "{} {}: {}",
            exe.display(),
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_cli(kiln: &Path, u: &Unit, words: &[String]) -> Result<(), String> {
    let out = Command::new(kiln)
        .args(words)
        .current_dir(&u.dir)
        .output()
        .map_err(|e| format!("{}: {e}", kiln.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{}: {} {}: {}",
            u.name,
            kiln.display(),
            words.join(" "),
            String::from_utf8_lossy(&out.stderr).lines().take(8).collect::<Vec<_>>().join("\n")
        ));
    }
    Ok(())
}

/// The single cache entry directory under `cache` (the CLI wrote one).
fn only_entry(cache: &Path) -> Result<PathBuf, String> {
    let dirs: Vec<PathBuf> = std::fs::read_dir(cache)
        .map_err(|e| format!("{}: {e}", cache.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("std.pcm").is_file())
        .collect();
    match &dirs[..] {
        [d] => Ok(d.clone()),
        _ => Err(format!(
            "{}: expected one entry with std.pcm, found {}",
            cache.display(),
            dirs.len()
        )),
    }
}

/// Prepares `u` unmeasured: the program name the CLI runs under, the
/// prefix and its PCHs, the module caches, and the detail line.
fn prepare(
    exe: &Path,
    list: &Path,
    kiln: &Path,
    scratch: &Path,
    u: &Unit,
) -> Result<(PathBuf, String), String> {
    let dir = u.scratch(scratch);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bin = scratch.join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    let cli = bin.join(&u.argv0);
    if !cli.exists() {
        std::os::unix::fs::symlink(kiln, &cli).map_err(|e| format!("{}: {e}", cli.display()))?;
    }
    if u.std {
        // The CLI fills a cache of its own per row (refs off, on).
        for row in [Row::CliPlain, Row::CliRefs] {
            run_cli(&cli, u, &u.with(&extra_words(u, row, scratch)))?;
        }
        // The entry's key names this program, so a CLI entry never hits
        // for it; seed the entry's own key with the CLI's module file, as
        // a caller that shared the cache would.
        for (row, from) in [(Row::SeededPlain, Row::CliPlain), (Row::SeededRefs, Row::CliRefs)] {
            let out = run_child(
                exe,
                &[
                    "std-key",
                    &list.display().to_string(),
                    &u.name,
                    row.name(),
                    &scratch.display().to_string(),
                ],
            )?;
            let want = out
                .lines()
                .find_map(|l| {
                    l.strip_prefix("REMARK no entry in '")?
                        .strip_suffix("' for 'std'; building it from its source")
                })
                .ok_or_else(|| format!("{}: no miss remark for {}: {out}", u.name, row.name()))?;
            let src = only_entry(&dir.join(from.std_cache()))?;
            let want = PathBuf::from(want);
            std::fs::create_dir_all(&want).map_err(|e| e.to_string())?;
            std::fs::copy(src.join("std.pcm"), want.join("std.pcm")).map_err(|e| e.to_string())?;
            let stamp =
                std::fs::read_to_string(src.join("std.stamp")).map_err(|e| e.to_string())?;
            let stamp = stamp.replace(
                &src.join("std.pcm").display().to_string(),
                &want.join("std.pcm").display().to_string(),
            );
            std::fs::write(want.join("std.stamp"), stamp).map_err(|e| e.to_string())?;
            let check = run_child(
                exe,
                &[
                    "std-key",
                    &list.display().to_string(),
                    &u.name,
                    row.name(),
                    &scratch.display().to_string(),
                ],
            )?;
            if !check.contains("REMARK using '") {
                return Err(format!("{}: the seeded cache misses: {check}", u.name));
            }
        }
    }
    if u.prefix {
        let text = std::fs::read_to_string(u.input()).map_err(|e| e.to_string())?;
        let inc = leading_includes(&text);
        if inc.is_empty() {
            return Err(format!("{}: no leading #include for the prefix", u.name));
        }
        std::fs::write(dir.join("prefix.h"), inc.join("\n") + "\n").map_err(|e| e.to_string())?;
        let (_, flags) = u.words.split_last().expect("a unit has a command");
        for (refs, pch) in [(false, "prefix-plain.pch"), (true, "prefix-refs.pch")] {
            let mut w: Vec<String> =
                flags.iter().filter(|f| *f != "-fsyntax-only").cloned().collect();
            if refs {
                w.push("-fkiln-written-refs".to_owned());
            }
            w.extend([
                "-x".to_owned(),
                "c++-header".to_owned(),
                dir.join("prefix.h").display().to_string(),
                "-o".to_owned(),
                dir.join(pch).display().to_string(),
            ]);
            run_cli(&cli, u, &w)?;
        }
    }
    let detail = run_child(
        exe,
        &["prepare", &list.display().to_string(), &u.name, &scratch.display().to_string()],
    )?;
    let mut detail =
        detail.lines().find(|l| l.starts_with("DETAIL ")).unwrap_or_default().to_owned();
    let keys = run_child(
        exe,
        &["outcome-detail", &list.display().to_string(), &u.name, &scratch.display().to_string()],
    )?;
    if let Some(l) = keys.lines().find(|l| l.starts_with("OUTCOME ")) {
        let _ = write!(detail, "; {l}");
    }
    Ok((cli, detail))
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

#[allow(clippy::too_many_lines, reason = "the run is one sequence of steps")]
fn run(args: &[String]) -> Result<(), String> {
    let mut list = None;
    let mut kiln = None;
    let mut runs = 3usize;
    let mut scratch = None;
    let mut only: Option<Vec<String>> = None;
    let mut rows_only: Option<Vec<Row>> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--kiln" => kiln = Some(PathBuf::from(value()?)),
            "--runs" => runs = value()?.parse().map_err(|_| "--runs: not a number")?,
            "--scratch" => scratch = Some(PathBuf::from(value()?)),
            "--only" => only = Some(value()?.split(',').map(str::to_owned).collect()),
            "--rows" => {
                rows_only = Some(
                    value()?
                        .split(',')
                        .map(|r| Row::parse(r).ok_or_else(|| format!("no row {r}")))
                        .collect::<Result<_, _>>()?,
                );
            }
            _ if list.is_none() && !a.starts_with('-') => list = Some(PathBuf::from(a)),
            _ => return Err(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    let list = list.ok_or(USAGE)?;
    let list = std::fs::canonicalize(&list).map_err(|e| format!("{}: {e}", list.display()))?;
    let kiln = kiln.ok_or("--kiln <kiln> is required")?;
    let kiln = std::fs::canonicalize(&kiln).map_err(|e| format!("{}: {e}", kiln.display()))?;
    let scratch = scratch.unwrap_or_else(|| std::env::temp_dir().join("kiln-entry-cost"));
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    let scratch = std::fs::canonicalize(&scratch).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut units = read_list(&list)?;
    if let Some(only) = &only {
        units.retain(|u| only.contains(&u.name));
    }
    let time_file = scratch.join("time.txt");
    let mut log = format!("load at start: {}\n", loadavg());
    eprintln!("preparing {} units", units.len());
    let mut clis = BTreeMap::new();
    let mut details = BTreeMap::new();
    for u in &units {
        let (cli, detail) = prepare(&exe, &list, &kiln, &scratch, u)?;
        eprintln!("  {}: {detail}", u.name);
        clis.insert(u.name.clone(), cli);
        details.insert(u.name.clone(), detail);
    }
    let mut samples: BTreeMap<(String, Row), Vec<Sample>> = BTreeMap::new();
    let mut tsv = String::from("round\tunit\trow\twall_ms\tcpu_ms\trss_kib\tok\tfields\n");
    for round in 0..runs {
        for u in &units {
            wait_for_quiet();
            let _ = writeln!(log, "round {} unit {}: load {}", round + 1, u.name, loadavg());
            for row in Row::of(u) {
                if rows_only.as_ref().is_some_and(|r| !r.contains(&row)) {
                    continue;
                }
                let s = if row.is_cli() {
                    let cli = &clis[&u.name];
                    measure(cli, &u.with(&extra_words(u, row, &scratch)), &u.dir, &time_file)
                } else {
                    let a = [
                        "one".to_owned(),
                        list.display().to_string(),
                        u.name.clone(),
                        row.name().to_owned(),
                        "--scratch".to_owned(),
                        scratch.display().to_string(),
                    ];
                    measure(&exe, &a, &u.dir, &time_file)
                };
                eprintln!(
                    "round {} {} {}: {:.0} ms wall, {:.0} ms cpu, {:.0} KiB",
                    round + 1,
                    u.name,
                    row.name(),
                    s.wall_ms,
                    s.cpu_ms,
                    s.rss_kib
                );
                let fields: Vec<String> =
                    s.fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let _ = writeln!(
                    tsv,
                    "{}\t{}\t{}\t{:.1}\t{:.1}\t{:.0}\t{}\t{}",
                    round + 1,
                    u.name,
                    row.name(),
                    s.wall_ms,
                    s.cpu_ms,
                    s.rss_kib,
                    s.ok,
                    fields.join(" ")
                );
                samples.entry((u.name.clone(), row)).or_default().push(s);
            }
        }
    }
    let _ = writeln!(log, "load at end: {}", loadavg());
    let mut table = String::new();
    let _ = writeln!(
        table,
        "| unit | row | wall ms | CPU ms | peak RSS MiB | parse ms | rows | spec rows | extents | \
         expansions | inclusions | lookups | files | KiB read | overlaid | loaders fired/registered | \
         notes |"
    );
    let _ = writeln!(table, "|{}", "---|".repeat(17));
    for u in &units {
        for row in Row::of(u) {
            let Some(v) = samples.get(&(u.name.clone(), row)) else { continue };
            let wall = median(&mut v.iter().map(|s| s.wall_ms).collect::<Vec<_>>());
            let cpu = median(&mut v.iter().map(|s| s.cpu_ms).collect::<Vec<_>>());
            let rss = median(&mut v.iter().map(|s| s.rss_kib).collect::<Vec<_>>());
            let parse = median(
                &mut v
                    .iter()
                    .filter_map(|s| s.fields.get("parse_ns")?.parse::<f64>().ok())
                    .collect::<Vec<_>>(),
            );
            let f = &v[0].fields;
            let get = |k: &str| f.get(k).cloned().unwrap_or_else(|| "-".to_owned());
            let mut notes = Vec::new();
            if v.iter().any(|s| !s.ok) {
                notes.push("a run failed".to_owned());
            }
            if counts_differ(v) {
                notes.push("counts differ between runs".to_owned());
            }
            if f.get("errors").is_some_and(|e| e != "0") {
                notes.push(format!("{} errors", get("errors")));
            }
            if let Some(n) = f.get("reloaded") {
                notes.push(format!("{n} files reloaded for the second parse"));
            }
            let kib = f
                .get("bytes")
                .and_then(|b| b.parse::<u64>().ok())
                .map_or_else(|| "-".to_owned(), |b| (b / 1024).to_string());
            let loaders = match (f.get("fired"), f.get("loaders")) {
                (Some(a), Some(b)) => format!("{a}/{b}"),
                _ => "-".to_owned(),
            };
            let parse = if row.is_cli() { "-".to_owned() } else { format!("{:.0}", parse / 1e6) };
            let _ = writeln!(
                table,
                "| {} | {} | {wall:.0} | {cpu:.0} | {:.0} | {parse} | {} | {} | {} | {} | {} | {} | {} | {kib} | {} | {loaders} | {} |",
                u.name,
                row.name(),
                rss / 1024.0,
                get("rows"),
                get("spec_rows"),
                get("extents"),
                get("exps"),
                get("incs"),
                get("lookups"),
                get("files"),
                get("overlaid"),
                notes.join("; ")
            );
        }
    }
    table.push_str(&outcome_table(&units, &samples));
    let _ = writeln!(table, "\nDetail (the `all` row: input, edited header, the rest):\n");
    for (name, d) in &details {
        let _ = writeln!(table, "- {name}: {d}");
    }
    let _ = writeln!(table, "\n{log}");
    std::fs::write(scratch.join("samples.tsv"), tsv).map_err(|e| e.to_string())?;
    std::fs::write(scratch.join("table.md"), &table).map_err(|e| e.to_string())?;
    print!("{table}");
    Ok(())
}

/// The `outcome` rows beside `plain`: what the digest adds, and its counts.
fn outcome_table(units: &[Unit], samples: &BTreeMap<(String, Row), Vec<Sample>>) -> String {
    let mut out = String::from(
        "\n| unit | outcome ms | wall over plain | peak RSS over plain | rows | live rows | \
         outcome KiB | live rows without a digest |\n|---|---|---|---|---|---|---|---|\n",
    );
    let mut any = false;
    for u in units {
        let of = |row| samples.get(&(u.name.clone(), row)).filter(|v| !v.is_empty());
        let Some(v) = of(Row::Outcome) else { continue };
        any = true;
        let mid =
            |v: &[Sample], f: fn(&Sample) -> f64| median(&mut v.iter().map(f).collect::<Vec<_>>());
        let over = |f: fn(&Sample) -> f64| {
            of(Row::Plain).map(|p| mid(p, f)).filter(|&p| p > 0.0).map_or_else(
                || "-".to_owned(),
                |p| format!("{:+.1}%", (mid(v, f) / p - 1.0) * 100.0),
            )
        };
        let ns = mid(v, |s| s.fields.get("outcome_ns").and_then(|n| n.parse().ok()).unwrap_or(0.0));
        let get = |k: &str| v[0].fields.get(k).cloned().unwrap_or_else(|| "-".to_owned());
        let _ = writeln!(
            out,
            "| {} | {:.1} | {} | {} | {} | {} | {} | {} |",
            u.name,
            ns / 1e6,
            over(|s| s.wall_ms),
            over(|s| s.rss_kib),
            get("outcome_rows"),
            get("outcome_live"),
            get("outcome_bytes")
                .parse::<u64>()
                .map_or_else(|e| e.to_string(), |b| (b / 1024).to_string()),
            get("outcome_unknown").replace(',', ", ")
        );
    }
    if any { out } else { String::new() }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let r = match args.first().map(String::as_str) {
        Some("run") => run(rest),
        Some("one") => one(rest),
        Some("prepare") => prepare_child(rest),
        Some("std-key") => std_key_child(rest),
        Some("outcome-detail") => outcome_detail(rest),
        Some("digest") => digest(rest),
        Some("digest-file") => digest_file(rest),
        Some("prefix-run") => prefix::run(rest),
        Some("prefix-one") => prefix::one(rest),
        Some("prefix-report") => prefix::report(rest),
        _ => Err(format!("{USAGE}\n{}", prefix::USAGE)),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kiln-entry-cost: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recording options of a row's entry options: `written_refs`,
    /// `written_ref_keys`, `decl_extents`, the record's scope,
    /// `record_lookups`.
    fn switches(r: Row) -> (bool, bool, bool, Option<PpRecordScope>, bool) {
        let o = r.options();
        (
            o.written_refs,
            o.written_ref_keys,
            o.decl_extents,
            o.pp_record.then_some(o.pp_record_scope),
            o.record_lookups,
        )
    }

    #[test]
    fn rows_differ_from_plain_only_in_their_option() {
        let plain = FrontEndOptions::default();
        let full = Some(PpRecordScope::Full);
        assert_eq!(switches(Row::Plain), (false, false, false, None, false));
        assert_eq!(switches(Row::Outcome), (false, false, false, None, false));
        assert_eq!(switches(Row::Refs), (true, false, false, None, false));
        assert_eq!(switches(Row::MapPass), (true, true, false, None, false));
        assert_eq!(switches(Row::RefsExtents), (true, false, true, None, false));
        assert_eq!(
            switches(Row::PpStructure),
            (false, false, false, Some(PpRecordScope::Structure), false)
        );
        assert_eq!(switches(Row::PpFull), (false, false, false, full, false));
        assert_eq!(switches(Row::Lookups), (false, false, false, None, true));
        assert_eq!(switches(Row::RefsPpLookups), (true, false, false, full, true));
        assert_eq!(switches(Row::RefsPpLookupsKeys), (true, true, false, full, true));
        assert_eq!(switches(Row::RefsPpLookupsExtents), (true, false, true, full, true));
        // The judging parse's set; the overlay rows differ from `all` only
        // in the overlay, which `one` adds.
        for r in [Row::All, Row::AllNoLayout, Row::AllOverlay, Row::AllLazy, Row::AllTwoParse] {
            assert_eq!(switches(r), (true, true, true, full, true), "{r:?}");
        }
        // Only the no-layout row declines the namespace layout (WP-5457).
        for (r, _) in ROWS {
            assert_eq!(r.options().ns_layout, r != Row::AllNoLayout, "{r:?}");
        }
        assert_eq!(switches(Row::SeededPlain), (false, false, false, None, false));
        assert_eq!(switches(Row::SeededRefs), (true, false, false, None, false));
        // Everything else is the entry's default.
        for (r, _) in ROWS {
            let o = r.options();
            assert_eq!(o.overlay.is_none(), plain.overlay.is_none());
            assert_eq!(o.pch_probe, plain.pch_probe);
            assert_eq!(o.own_thread, plain.own_thread);
            assert!(!o.written_ref_marks && !o.clause_extents && !o.odr_uses);
            assert!(!o.pp_record_resolve_skipped && !o.fn_names && !o.static_init_facts);
            assert!(!o.token_table && !o.consulted_bytes && o.pp_shadow.is_none());
        }
    }

    #[test]
    fn cli_rows_differ_only_in_their_words() {
        let u = Unit {
            name: "u".to_owned(),
            dir: PathBuf::from("/w"),
            argv0: "kiln++".to_owned(),
            edit: Some(PathBuf::from("/w/h.h")),
            prefix: true,
            std: false,
            words: vec!["-fsyntax-only".to_owned(), "u.cpp".to_owned()],
        };
        let s = Path::new("/s");
        let w = |r| u.with(&extra_words(&u, r, s)).join(" ");
        assert_eq!(w(Row::CliPlain), "-fsyntax-only u.cpp");
        assert_eq!(w(Row::CliRefs), "-fsyntax-only -fkiln-written-refs u.cpp");
        assert_eq!(w(Row::CliInclude), "-fsyntax-only -include /s/units/u/prefix.h u.cpp");
        assert_eq!(w(Row::CliPch), "-fsyntax-only -include-pch /s/units/u/prefix-plain.pch u.cpp");
        assert_eq!(
            w(Row::CliPchRefs),
            "-fsyntax-only -fkiln-written-refs -include-pch /s/units/u/prefix-refs.pch u.cpp"
        );
        // Every entry row parses the unit's own command.
        for r in Row::of(&u).into_iter().filter(|r| !r.is_cli()) {
            assert_eq!(w(r), "-fsyntax-only u.cpp", "{r:?}");
        }
        let std = Unit { std: true, prefix: false, ..u };
        let w = |r| std.with(&extra_words(&std, r, s)).join(" ");
        assert_eq!(
            w(Row::Refs),
            "-fsyntax-only -fmodules-cache-path=/s/units/u/cache-cli-plain u.cpp"
        );
        assert_eq!(
            w(Row::SeededRefs),
            "-fsyntax-only -fmodules-cache-path=/s/units/u/cache-seed-refs u.cpp"
        );
        assert!(Row::of(&std).contains(&Row::SeededPlain));
        assert!(!Row::of(&std).contains(&Row::CliPch));
    }

    #[test]
    fn the_prefix_is_the_leading_include_block_at_depth_zero() {
        let text = "//===- x.cpp ---===//\n/* a\n b */\n#include \"a.h\"\n#ifdef _WIN32\n\
                    #include <windows.h>\n#endif\n#include <vector>\n\nusing namespace x;\n\
                    #include \"late.h\"\n";
        assert_eq!(leading_includes(text), ["#include \"a.h\"", "#include <vector>"]);
    }

    /// The digest lines of the tracked inputs (`Inputs/`, each
    /// parsed with `-std=c++26 -fsyntax-only` or its `// words:` line,
    /// then `DIGEST_TARGET`), all in one process, the first parsed again
    /// last: the key and extent tables of every kind of unit WP-5452's
    /// caches must leave unchanged. `KILN_ENTRY_COST_BLESS=1` rewrites
    /// `Inputs/digests.txt`.
    ///
    /// Known limit: the canonical text holds raw ids (`DeclId`,
    /// `ArgListId`, type slots), which count the target's builtin and
    /// implicit declarations. A change that adds a builtin or an implicit
    /// declaration shifts them, and must regenerate the file. Diagnostic
    /// ids in `SubstFail::reason` are printed by name (`FailReason::spelling`)
    /// and so adding a diagnostic does not move the digests.
    #[test]
    fn the_tables_of_the_digest_inputs_are_unchanged() {
        // The inputs are target-free C++, but the raw ids differ per target
        // (each target has its own builtins), so every input is parsed for
        // one pinned target, x86_64 Linux, whatever the host is.
        const DIGEST_TARGET: &str = "--target=x86_64-unknown-linux-gnu";
        const REGENERATE: &str = "KILN_ENTRY_COST_BLESS=1 cargo test -p kiln_entry_cost \
                                  the_tables_of_the_digest_inputs_are_unchanged";
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("Inputs");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "cpp" || x == "cppm"))
            .collect();
        files.sort();
        assert!(files.len() >= 6, "{files:?}");
        let line = |f: &Path| {
            let text = std::fs::read_to_string(f).unwrap();
            let mut words: Vec<String> =
                match text.lines().next().and_then(|l| l.strip_prefix("// words:")) {
                    Some(w) => w.split_whitespace().map(str::to_owned).collect(),
                    None => vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()],
                };
            words.push(DIGEST_TARGET.to_owned());
            words.push(f.file_name().unwrap().to_string_lossy().into_owned());
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            format!("{name} {}\n", digest_one("kiln++", &words, Some(&dir), None).unwrap())
        };
        let mut got = String::new();
        for f in &files {
            got.push_str(&line(f));
        }
        let again = line(&files[0]);
        assert!(got.starts_with(&again), "a second parse in one process differs: {again}");
        let expected = dir.join("digests.txt");
        if std::env::var_os("KILN_ENTRY_COST_BLESS").is_some() {
            std::fs::write(&expected, &got).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&expected).unwrap_or_default(),
            got,
            "Inputs/digests.txt is stale; a change meant to alter the tables \
             regenerates it with `{REGENERATE}`"
        );
        // Every kind the inputs stand for recorded keys and extents.
        for l in got.lines() {
            assert!(!l.contains(" keys_n=0 "), "{l}");
            assert!(!l.contains(" extents_n=0 "), "{l}");
        }
    }

    /// The tables twin of WP-5457: every table the judging parse records,
    /// and the using-directive witnesses read from them, are the same
    /// with the namespace layout declined.
    #[test]
    fn declining_the_layout_changes_no_table_of_the_digest_inputs() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("Inputs");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "cpp" || x == "cppm"))
            .collect();
        files.sort();
        assert!(files.len() >= 6, "{files:?}");
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            let mut words: Vec<String> =
                match text.lines().next().and_then(|l| l.strip_prefix("// words:")) {
                    Some(w) => w.split_whitespace().map(str::to_owned).collect(),
                    None => vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()],
                };
            // The pinned target of `the_tables_of_the_digest_inputs_are_unchanged`.
            words.push("--target=x86_64-unknown-linux-gnu".to_owned());
            words.push(f.file_name().unwrap().to_string_lossy().into_owned());
            let line = |no_layout| {
                let mode = DigestMode { no_layout, more: true };
                digest_with("kiln++", &words, Some(&dir), None, mode).unwrap()
            };
            let (on, off) = (line(false), line(true));
            assert_eq!(on, off, "{}", f.display());
            assert!(on.contains(" witness="), "{on}");
        }
    }

    #[test]
    fn every_count_but_the_parse_time_must_agree_between_runs() {
        let run = |fields: &str| Sample {
            wall_ms: 1.0,
            cpu_ms: 1.0,
            rss_kib: 1.0,
            ok: true,
            fields: fields
                .split_whitespace()
                .filter_map(|w| w.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        };
        let base = "rows=4 spec_rows=2 extents=3 exps=5 incs=6 lookups=7 files=8 bytes=9 \
                    overlaid=1 fired=8 loaders=8 reloaded=7 errors=0 parse_ns=100 outcome_ns=5 outcome_live=3";
        assert!(!counts_differ(&[run(base), run(&base.replace("parse_ns=100", "parse_ns=200"))]));
        assert!(!counts_differ(&[run(base)]));
        for (k, v) in run(base).fields {
            if TIMINGS.contains(&k.as_str()) {
                continue;
            }
            let changed = base.replace(&format!("{k}={v}"), &format!("{k}={v}0"));
            assert!(counts_differ(&[run(base), run(base), run(&changed)]), "{k}");
            let dropped = base.replace(&format!("{k}={v}"), "");
            assert!(counts_differ(&[run(base), run(&dropped)]), "{k} missing");
        }
    }

    #[test]
    fn the_list_parses() {
        let dir = std::env::temp_dir().join(format!("kiln-entry-cost-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = dir.join("list.txt");
        std::fs::write(
            &list,
            "# c\nunit a\nargv0 clang++-19\nedit h.h\nprefix\ncmd -std=c++20 -fsyntax-only a.cpp\n\
             unit b\nstd\ncmd b.cpp\n",
        )
        .unwrap();
        let units = read_list(&list).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].argv0, "clang++-19");
        assert_eq!(units[0].edit, Some(base.join("h.h")));
        assert!(units[0].prefix && !units[0].std);
        assert_eq!(units[0].input(), base.join("a.cpp"));
        assert_eq!(units[1].argv0, "kiln++");
        assert!(units[1].std && units[1].edit.is_none());
        assert!(!Row::of(&units[1]).contains(&Row::AllLazy));
        std::fs::write(&list, "cmd x\n").unwrap();
        assert!(read_list(&list).is_err());
        std::fs::remove_file(&list).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
