//! WP-5950: `WrittenRefs::subst_relies_on`, the things a substitution key
//! relies on directly (spec/ast.md §18.14.11 "Certified").
//!
//! `WrittenRefs::subst_certified` is built on that accessor, so comparing
//! the two alone would miss an edge that both lose. The checks here start
//! from the stored lists instead (`subst_delegations`, `subst_attempts_at`)
//! and state the rule a second time ([`stated`]):
//!
//! - the accessor gives exactly the stated edges, for every key;
//! - `subst_certified` is the closure over the accessor's edges, walked
//!   here key by key: every key reached, the first included, has account 0
//!   and is not diverged, and gives no keyless edge that is not trivial.
//!
//! Both run over the written-reference conformance corpus and over all
//! C++20 headers of the installed standard libraries, at both
//! `-fclang-compat=` levels.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use kiln_ast::Ast;
use kiln_ast::written_refs::{SelectionPlace, SubstKeyId, SubstKind, SubstRelied, WrittenRefs};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

/// Which attempts at a key's own place [`stated`] counts as reliance.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Attempts {
    /// The rule: all but the key itself and `BaseClause` keys.
    Rule,
    /// None: what a reader of the delegation records alone sees.
    None,
    /// All of them, `BaseClause` keys too.
    All,
}

/// What `id` relies on, from the two stored lists.
fn stated(ast: &Ast, id: SubstKeyId, which: Attempts) -> Vec<SubstRelied> {
    let refs = &ast.written_refs;
    let mut out = Vec::new();
    for &delegation in refs.subst_delegations(id) {
        out.push(match refs.subst_delegation_key(delegation) {
            Some(target) => SubstRelied::Key(target),
            None => {
                let trivial = refs.is_delegation_trivial(ast, delegation);
                SubstRelied::Keyless { delegation, trivial }
            }
        });
    }
    for &attempt in refs.subst_attempts_at(SelectionPlace::Subst(id)) {
        let counts = match which {
            Attempts::Rule => {
                attempt != id && refs.subst_key(attempt).kind != SubstKind::BaseClause
            }
            Attempts::None => false,
            Attempts::All => true,
        };
        if counts {
            out.push(SubstRelied::Key(attempt));
        }
    }
    out
}

/// A closure walk over `edges`, as a reader does it: one key at a time,
/// with the keys it has visited.
struct Walk<'a> {
    refs: &'a WrittenRefs,
    edges: &'a [Vec<SubstRelied>],
    /// The last start that visited each key, plus one.
    seen: Vec<usize>,
    stack: Vec<SubstKeyId>,
}

/// What one walk found.
struct Reached {
    /// Every key reached has account 0 and is not diverged, and every
    /// keyless edge is trivial.
    clean: bool,
    keys: usize,
    /// The start is reached again through another key.
    cycle: bool,
}

impl<'a> Walk<'a> {
    fn new(refs: &'a WrittenRefs, edges: &'a [Vec<SubstRelied>]) -> Self {
        Walk { refs, edges, seen: vec![0; edges.len()], stack: Vec::new() }
    }

    fn from(&mut self, start: SubstKeyId) -> Reached {
        let mark = start.index() + 1;
        let mut out = Reached { clean: true, keys: 0, cycle: false };
        self.seen[start.index()] = mark;
        self.stack.push(start);
        while let Some(k) = self.stack.pop() {
            out.keys += 1;
            out.clean &=
                self.refs.subst_key(k).unaccounted() == Some(0) && !self.refs.subst_diverged(k);
            for &edge in &self.edges[k.index()] {
                match edge {
                    SubstRelied::Key(t) => {
                        out.cycle |= t == start && k != start;
                        if self.seen[t.index()] != mark {
                            self.seen[t.index()] = mark;
                            self.stack.push(t);
                        }
                    }
                    SubstRelied::Keyless { trivial, .. } => out.clean &= trivial,
                }
            }
        }
        out
    }
}

/// How much of the rule the checked units use, so that a corpus that stops
/// exercising a part of it fails the test.
#[derive(Clone, Copy, Debug, Default)]
struct Used {
    keys: usize,
    certified: usize,
    key_edges: usize,
    keyless_trivial: usize,
    keyless_open: usize,
    self_attempts: usize,
    base_attempts: usize,
    cycles: usize,
    /// Keys whose verdict is another one without the attempts.
    by_attempt: usize,
    /// Keys whose verdict would be another one with the `BaseClause`
    /// attempts.
    by_exception: usize,
    /// Keys reached, summed over the starts.
    reached: usize,
    largest: usize,
}

impl Used {
    fn add(&mut self, o: Used) {
        self.keys += o.keys;
        self.certified += o.certified;
        self.key_edges += o.key_edges;
        self.keyless_trivial += o.keyless_trivial;
        self.keyless_open += o.keyless_open;
        self.self_attempts += o.self_attempts;
        self.base_attempts += o.base_attempts;
        self.cycles += o.cycles;
        self.by_attempt += o.by_attempt;
        self.by_exception += o.by_exception;
        self.reached += o.reached;
        self.largest = self.largest.max(o.largest);
    }
}

/// Checks every key of a unit; a difference is a line in `failures`.
fn check_unit(name: &str, ast: &Ast, failures: &mut String) -> Used {
    let refs = &ast.written_refs;
    let certified = refs.subst_certified(ast);
    let given: Vec<Vec<SubstRelied>> =
        refs.subst_keys().map(|(id, _)| refs.subst_relies_on(ast, id).collect()).collect();
    let all = |which| -> Vec<Vec<SubstRelied>> {
        refs.subst_keys().map(|(id, _)| stated(ast, id, which)).collect()
    };
    let (rule, without, every) = (all(Attempts::Rule), all(Attempts::None), all(Attempts::All));
    let mut used = Used { keys: given.len(), ..Used::default() };
    assert_eq!(certified.len(), given.len(), "{name}");
    let mut walk = Walk::new(refs, &given);
    let mut walk_without = Walk::new(refs, &without);
    let mut walk_every = Walk::new(refs, &every);
    for (id, key) in refs.subst_keys() {
        let i = id.index();
        if given[i] != rule[i] {
            let _ = writeln!(
                failures,
                "{name}: key {i} ({:?}): the accessor gives {:?}, the stored lists {:?}",
                key.kind, given[i], rule[i]
            );
        }
        let reached = walk.from(id);
        if reached.clean != certified[i] {
            let _ = writeln!(
                failures,
                "{name}: key {i} ({:?}): certified {}, the closure says {}",
                key.kind, certified[i], reached.clean
            );
        }
        for edge in &given[i] {
            match edge {
                SubstRelied::Key(_) => used.key_edges += 1,
                SubstRelied::Keyless { trivial: true, .. } => used.keyless_trivial += 1,
                SubstRelied::Keyless { trivial: false, .. } => used.keyless_open += 1,
            }
        }
        for &t in refs.subst_attempts_at(SelectionPlace::Subst(id)) {
            used.self_attempts += usize::from(t == id);
            used.base_attempts +=
                usize::from(t != id && refs.subst_key(t).kind == SubstKind::BaseClause);
        }
        used.certified += usize::from(certified[i]);
        used.cycles += usize::from(reached.cycle);
        used.by_attempt += usize::from(walk_without.from(id).clean != certified[i]);
        used.by_exception += usize::from(walk_every.from(id).clean != certified[i]);
        used.reached += reached.keys;
        used.largest = used.largest.max(reached.keys);
    }
    used
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn keys_on() -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    opts
}

/// The `-std=` and `args:` flags of a corpus file's directives. An
/// include directory is relative to the repository root, as for the
/// harness (spec/harness.md).
fn flags(src: &str) -> Vec<String> {
    let test_dir = root().join("tests/conformance/written_refs").display().to_string();
    let mut std = "c++26";
    let mut out = Vec::new();
    for line in src.lines() {
        if let Some(s) = line.strip_prefix("//@ std:") {
            std = s.trim();
        } else if let Some(args) = line.strip_prefix("//@ args:") {
            out.extend(args.split_whitespace().map(|w| {
                let w = w.replace("%{test_dir}", &test_dir);
                match w.strip_prefix("-I") {
                    Some(d) if !d.is_empty() && Path::new(d).is_relative() => {
                        format!("-I{}", root().join(d).display())
                    }
                    _ => w,
                }
            }));
        }
    }
    out.insert(0, format!("-std={std}"));
    out
}

/// Every unit of `tests/conformance/written_refs/` the front end reads by
/// itself, at both levels.
#[test]
fn certified_is_the_closure_over_the_corpus() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("tests/conformance/written_refs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = String::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut used = Used::default();
        let mut units = 0;
        for f in &files {
            let src = std::fs::read_to_string(f).unwrap();
            let name = format!("{} {compat}", f.file_name().unwrap().to_string_lossy());
            let mut args = vec!["--target=x86_64-unknown-linux-gnu".to_owned()];
            args.extend(flags(&src));
            args.extend([compat, "-fsyntax-only"].map(str::to_owned));
            args.push(f.display().to_string());
            // A unit with an error is checked too: its keys are committed
            // as far as it got.
            let Ok(report) = run_front_end("kiln++", &args, keys_on(), |fe| {
                let mut lines = String::new();
                let used = check_unit(&name, fe.ast, &mut lines);
                (used, lines)
            }) else {
                continue;
            };
            let Some((u, lines)) = report.value else { continue };
            if std::env::var_os("KILN_RELIANCE_STATS").is_some() {
                eprintln!("unit {name}: {u:?}");
            }
            units += 1;
            used.add(u);
            failures.push_str(&lines);
        }
        eprintln!("corpus {compat}: {units} of {} files, {used:?}", files.len());
    }
    assert!(failures.is_empty(), "{failures}");
}
