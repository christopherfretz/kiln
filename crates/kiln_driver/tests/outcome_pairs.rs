//! WP-6892: the outcome digest over pairs of programs (spec/sema.md
//! "Outcome digest"). Each directory of `tests/outcome/`, at the root of
//! the repository, holds a unit before and after an edit: the files
//! `before.cpp` and `after.cpp`, or the directories `before/` and `after/`
//! with the same layout, where the file `main` beside them names the main
//! file in each (`src/a.cpp`) and an optional file `args` holds the command
//! line (`-std=c++23` without it; relative paths are those of the side's
//! directory). A pair of directories may include system headers. It is
//! skipped, with a line printed, on a host that lacks one.
//!
//! The file `expect` says what the comparison must find:
//!
//! ```text
//! # a comment
//! rename old -> app            the map: this (or `rename old app`), or
//! move old -> app: Pt, f(int)  these declarations of a namespace, or
//! move old -> app              all of them, or
//! identity                     no name changes
//! stay Pt, detail::Q, f(char)  with a move: what does not move. It can be
//!                              any declaration of the namespace or of one
//!                              inside it, and a specialization whose
//!                              template moves, such as `Box<int>`
//! args -std=c++23              more command line
//! after-args -O1               more command line of the second side only
//! unit unknown                 the unit verdict: equal, equal-in-core,
//!                              unknown, different, or `refused` and the
//!                              error that the move gives
//! unit refused InvalidStay     a rejected move instead of a verdict
//! different old::emit<int>     a row's verdict, by the entity's name, with
//! added app::put(int)          its parameters where the name is not enough
//! equal old::f
//! removed old::f
//! unknown NotCovered(class) A  an unknown row with its reason
//! equal-in-core old::g position name_text
//! live-on-one-side old::g      not compared, and the unit is different
//! not-live app::Box<int>       live on neither side
//! non-live-unequal 1           how many such pairs are known not to be
//!                              equal, without the line none
//! ir differs                   the LLVM IR at `-O0` is not the same, so an
//!                              equal unit would be wrong
//! init-order different         the order the unit starts its variables in,
//!                              without the line equal
//! ```
//!
//! Every pair runs without the builtin-macro literal table and with it. A
//! line after `plain` holds only without the table, one after `table` only
//! with it (`table equal-in-core old::g position`).
//!
//! A pair is also compared from its end to its start, under the inverse of
//! the map. For stays with template arguments, an unnamed namespace in
//! the source or a removed row, the member list need not describe the
//! inverse. Compare those projected outcomes in both orders instead.
//! The other order gives the same verdicts mirrored, unless `reverse`
//! lines say what it gives. They are then all of its lines, with the names
//! and the direction of the edit:
//!
//! ```text
//! reverse unit equal           the unit verdict of the other order
//! reverse equal old::f         a row's, and so on
//! ```
//!
//! Of a pair whose unit is equal the LLVM IR is compared too, item by item
//! at `-O0`, and then the order of its definitions. In the names of the first side the map is applied to full
//! paths, and only to what moves: a rename to what is below the namespace, a
//! move to the declarations that it names, or to all but the ones that stay,
//! with what is in them. No other name is changed, none of the second side
//! is, and two symbols of one side must not get one name by that.
//!
//! A row that no line names must be equal, or live on neither side and not
//! compared; an `equal` line says that there is such a live row. In a pair
//! of directories a row of an entity written outside them, in a system
//! header, may be unknown. A name is the one before the edit; an added row
//! has only the one after it. When the removed and added rows print
//! the same name, give both lines. Each must match its own direction.
#![forbid(unsafe_code)]

#[path = "../../../xtask/outcome-diff/src/ir.rs"]
mod ir;
mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kiln_abi::vtable::{VTableError, vtable_layout};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{Level, MacroChain, Physical, SharedBuffer};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::outcome::{
    Comparison, Components, EditSide, OutcomeMap, RowKind, RowState, RowVerdict, UnitOutcome,
    UnitVerdict, UnknownReason, compare, unit_outcome, walker_config_of,
};
use kiln_driver::templ_opts::stack_size_of;
use kiln_driver::{
    DeclIdentityMove, DeclIdentityMoveError, DestinationCollisionKind, Io, NamespaceRename,
    SharedWriter, run_as,
};
use kiln_sema::outcome::{RowReferences, Uncovered, row_references};
use kiln_sema::target::target_of;

/// The name map of an `expect` file.
#[derive(Clone, Debug)]
enum Map {
    Identity,
    Rename {
        from: String,
        to: String,
    },
    /// `names` is `None` for all of the namespace.
    Move {
        from: String,
        to: String,
        names: Option<Vec<String>>,
        stay: Vec<String>,
        /// The full names of what does not move because it was in `from`
        /// before the edit, for the way back.
        there: Vec<String>,
    },
}

impl Map {
    /// The map of the reversed edit; `before` is the side of the edit's
    /// own. What stayed is not in the namespace that moves back, and what
    /// was there already stays.
    fn inverse(&self, before: &Side, comparison: &Comparison) -> Option<Self> {
        Some(match self {
            Self::Identity => Self::Identity,
            Self::Rename { from, to } => Self::Rename { from: to.clone(), to: from.clone() },
            Self::Move { from, to, names, stay, there: _ } => {
                // A retained specialization, an unnamed namespace that
                // would have to be split, or a missing partner for a stay
                // cannot be expressed by moving back the same member list.
                if !stay.is_empty()
                    && (stay.iter().any(|name| name.contains('<'))
                        || before.unnamed_in_source
                        || comparison.rows.iter().any(|row| row.verdict == RowVerdict::Removed))
                {
                    return None;
                }
                Self::Move {
                    from: to.clone(),
                    to: from.clone(),
                    // A listed member that stayed is absent from the source
                    // of the inverse move.
                    names: names.as_ref().map(|list| {
                        list.iter().filter(|name| !stay.contains(name)).cloned().collect()
                    }),
                    stay: Vec::new(),
                    there: before.target.clone(),
                }
            }
        })
    }
}

/// What a line says about the rows of one name.
#[derive(Debug)]
struct Line {
    verdict: String,
    name: String,
}

#[derive(Debug)]
struct Expect {
    map: Map,
    args: Vec<String>,
    /// More command line of the second side.
    after_args: Vec<String>,
    unit: String,
    ir_differs: bool,
    init_order: String,
    non_live_unequal: usize,
    lines: Vec<Line>,
    /// What the other order gives where it is not the mirrored verdicts.
    reverse: Option<Box<Self>>,
}

impl Expect {
    fn new() -> Self {
        Self {
            map: Map::Identity,
            args: Vec::new(),
            after_args: Vec::new(),
            ir_differs: false,
            unit: String::new(),
            init_order: "equal".to_owned(),
            non_live_unequal: 0,
            lines: Vec::new(),
            reverse: None,
        }
    }

    /// Takes a line that says a verdict.
    fn verdict_line(&mut self, line: &str) {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "unit" => rest.clone_into(&mut self.unit),
            "ir" => {
                assert_eq!(rest, "differs");
                self.ir_differs = true;
            }
            "init-order" => rest.clone_into(&mut self.init_order),
            "non-live-unequal" => self.non_live_unequal = rest.parse().expect("a number"),
            _ => self.lines.push(row_line(word, rest)),
        }
    }
}

/// `A -> B`, or `A B`.
fn arrow(text: &str) -> (String, String) {
    let (from, to) = text
        .split_once(" -> ")
        .or_else(|| text.split_once(' '))
        .unwrap_or_else(|| panic!("no two names in {text:?}"));
    (from.trim().to_owned(), to.trim().to_owned())
}

/// Splits at the commas outside parentheses and angle brackets.
fn names(text: &str) -> Vec<String> {
    let (mut out, mut depth) = (vec![String::new()], 0);
    for c in text.chars() {
        match c {
            '(' | '<' => depth += 1,
            ')' | '>' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out.iter().map(|s| s.trim().to_owned()).collect()
}

/// The length of the reason at the start of `text`: a word, with what it
/// holds in parentheses.
fn reason_len(text: &str) -> usize {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ' ' if depth == 0 => return i,
            _ => {}
        }
    }
    text.len()
}

fn row_line(word: &str, rest: &str) -> Line {
    let line = |verdict: String, name: &str| Line { verdict, name: name.trim().to_owned() };
    match word {
        "equal" | "different" | "added" | "removed" | "live-on-one-side" | "not-live" => {
            line(word.to_owned(), rest)
        }
        "unknown" => {
            let (reason, name) = rest.split_at(reason_len(rest));
            line(format!("unknown {reason}"), name)
        }
        "equal-in-core" => {
            let mut name = rest;
            let mut parts = Vec::new();
            while let Some((head, last)) = name.rsplit_once(' ')
                && ["position", "name_text", "spelled_text"].contains(&last)
            {
                parts.insert(0, last);
                name = head;
            }
            line(format!("equal-in-core {}", parts.join(" ")), name)
        }
        other => panic!("unknown line {other:?} {rest:?}"),
    }
}

/// The command-line flag that keeps the builtin-macro literal table.
const TABLE: &str = "-fkiln-builtin-literals";

/// `line` in the mode with the literal table or without it, if it holds
/// there.
fn in_mode(line: &str, table: bool) -> Option<&str> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "plain" => (!table).then_some(rest),
        "table" => table.then_some(rest),
        _ => Some(line),
    }
}

fn parse_expect(text: &str, table: bool) -> Expect {
    let mut e = Expect::new();
    let mut staying = Vec::new();
    if table {
        e.args.push(TABLE.to_owned());
    }
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    for l in lines.filter_map(|l| in_mode(l, table)) {
        let (word, rest) = l.split_once(' ').unwrap_or((l, ""));
        match word {
            "identity" => e.map = Map::Identity,
            "rename" => {
                let (from, to) = arrow(rest);
                e.map = Map::Rename { from, to };
            }
            "move" => {
                let (from, rest) = arrow(rest);
                let (to, list) = match rest.split_once(": ") {
                    Some((to, list)) => (to.trim().to_owned(), Some(names(list))),
                    None => (rest, None),
                };
                e.map = Map::Move { from, to, names: list, stay: Vec::new(), there: Vec::new() };
            }
            "stay" => staying.extend(names(rest)),
            "args" => e.args.extend(rest.split_whitespace().map(str::to_owned)),
            "after-args" => e.after_args.extend(rest.split_whitespace().map(str::to_owned)),
            "reverse" => {
                e.reverse.get_or_insert_with(|| Box::new(Expect::new())).verdict_line(rest);
            }
            _ => e.verdict_line(l),
        }
    }
    if let Map::Move { from: _, to: _, names: _, stay, there: _ } = &mut e.map {
        *stay = staying;
    } else {
        assert!(staying.is_empty(), "`stay` without a move");
    }
    e
}

/// The outcome of one file and the names of its rows' entities.
#[derive(Debug)]
struct Side {
    outcome: UnitOutcome,
    names: BTreeMap<u32, String>,
    /// What the namespace a move goes to holds.
    target: Vec<String>,
    unnamed_in_source: bool,
    directory: Option<PathBuf>,
}

impl Side {
    /// Whether `d` is written outside the directory of the side.
    fn is_foreign(&self, d: DeclId) -> bool {
        let place = self.outcome.entity(d).and_then(|e| e.place.as_ref());
        self.directory.as_ref().is_some_and(|dir| {
            place.is_none_or(|p| {
                let file = Path::new(&*p.file);
                file.is_absolute() && !file.starts_with(dir)
            })
        })
    }
}

/// The name of an entity: whole scope, a class with its arguments, a
/// function with its parameters.
fn name_of(names: &AstNames<'_>, ast: &Ast, d: DeclId) -> String {
    let n = ast.decls.get(d);
    match (n.kind(), n.ty()) {
        (DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization | DeclKind::Enum, Some(t)) => {
            names.type_key(t)
        }
        _ => names.decl_key(d),
    }
}

/// Whether `text` names the entity whose full name is `full`: all of it, or
/// all before the parameters.
fn is_named(full: &str, text: &str) -> bool {
    let Some(rest) = full.strip_prefix(text) else { return false };
    let mut depth = 0;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return c == ')' && !rest[i + 1..].starts_with("::");
        }
    }
    rest.is_empty()
}

/// The declarations of a namespace that a move names, by the path of the
/// namespace.
struct Members<'a> {
    ast: &'a Ast,
    names: AstNames<'a>,
}

impl Members<'_> {
    fn is_namespace(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).kind() == DeclKind::Namespace
    }

    fn has_namespace(&self, path: &str) -> bool {
        self.firsts().any(|d| self.is_namespace(d) && self.names.decl_key(d) == path)
    }

    /// The path of the namespace that `d` is declared in.
    fn scope(&self, d: DeclId) -> Option<String> {
        let mut c = self.ast.decls.get(d).ctx()?;
        while [DeclKind::LinkageSpec, DeclKind::Export].contains(&self.ast.decls.get(c).kind()) {
            c = self.ast.decls.get(c).ctx()?;
        }
        self.is_namespace(c).then(|| self.names.decl_key(c))
    }

    // Enumerating a namespace must not turn a friend carried by its
    // class into an explicit request to move the friend separately.
    // A name supplied by the pair itself still goes through named().
    fn independent(&self, d: DeclId) -> bool {
        DeclIdentityMove::owners_of(self.ast, d).is_some_and(|owners| {
            matches!(
                self.ast.decls.get(owners[0]).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            )
        })
    }

    // Resolve spellings before normalizing. In particular, the name of
    // a binding is not the name of its decomposition.
    fn entries(&self, ids: impl IntoIterator<Item = DeclId>) -> Vec<DeclId> {
        let mut entries: Vec<_> = ids
            .into_iter()
            .filter_map(|d| DeclIdentityMove::selection_entry(self.ast, d).unwrap())
            .collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    /// What the namespace `scope` declares, specializations aside.
    fn of(&self, scope: &str) -> Vec<DeclId> {
        self.entries(self.firsts().filter(|&d| {
            let n = self.ast.decls.get(d);
            let entity = matches!(
                n.kind(),
                DeclKind::Namespace
                    | DeclKind::CXXRecord
                    | DeclKind::Enum
                    | DeclKind::Function
                    | DeclKind::Var
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::ClassTemplate
                    | DeclKind::FunctionTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::Concept
            );
            entity
                && !n.flags().contains(DeclFlags::IMPLICIT)
                && self.ast.spec_info(d).is_none()
                && self.scope(d).is_some_and(|s| s == scope)
                && self.independent(d)
        }))
    }

    /// What is declared in the namespace `scope` and in those inside it,
    /// without the namespaces.
    fn below(&self, scope: &str) -> Vec<DeclId> {
        let (mut open, mut found) = (self.of(scope), Vec::new());
        while let Some(d) = open.pop() {
            if self.is_namespace(d) {
                open.extend(self.of(&self.names.decl_key(d)));
            } else {
                found.push(d);
            }
        }
        found
    }

    /// The names of [`Self::below`].
    fn held(&self, scope: &str) -> Vec<String> {
        let below = self.below(scope);
        below.into_iter().map(|d| name_of(&self.names, self.ast, d)).collect()
    }

    fn firsts(&self) -> impl Iterator<Item = DeclId> {
        self.ast.decls.ids().filter(|&d| self.ast.first(d) == d)
    }

    /// The declarations that `text` names from inside the namespace
    /// `from`: also specializations when it has arguments.
    fn matching(&self, from: &str, text: &str) -> Vec<DeclId> {
        let found: Vec<DeclId> = self
            .firsts()
            .filter(|&d| {
                let in_from = self.scope(d).is_some_and(|s| {
                    s.strip_prefix(from).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                });
                let full = name_of(&self.names, self.ast, d);
                let own = full.strip_prefix(from).and_then(|s| s.strip_prefix("::"));
                in_from
                    && own.is_some_and(|own| {
                        is_named(own, text)
                            || self.ast.spec_info(d).is_none()
                                && own.strip_prefix(text).is_some_and(|r| r.starts_with('<'))
                    })
            })
            .collect();
        assert!(!found.is_empty(), "{text} in {from}");
        found
    }

    fn named(&self, from: &str, text: &str) -> Vec<DeclId> {
        self.entries(self.matching(from, text))
    }

    // A bound entry is ignored by the API. The inverse pair would try
    // to find its name in the other namespace even though it never moved.
    fn missing_owner(&self, from: &str, names: &[String], picked: &[DeclId]) -> Option<String> {
        // A listed overload can share its name with a bound friend.
        let selectable = |d| {
            if DeclIdentityMove::selection_entry(self.ast, d).unwrap().is_some() {
                return true;
            }
            let mut parent = d;
            while let Some(owners) = DeclIdentityMove::owners_of(self.ast, parent) {
                parent = owners[0];
                if DeclIdentityMove::selection_entry(self.ast, parent)
                    .unwrap()
                    .is_some_and(|entry| picked.contains(&entry))
                {
                    return true;
                }
                if parent == self.ast.tu {
                    break;
                }
            }
            false
        };
        names.iter().find(|name| !self.matching(from, name).into_iter().any(selectable)).cloned()
    }

    /// Selects a namespace as it is, also when the destination exists. The
    /// way back takes one apart again: it lists the members, because what
    /// was `there` stays.
    fn moved(
        &self,
        from: &str,
        to: &str,
        names: Option<&[String]>,
        stay: &[String],
        there: &[String],
    ) -> (Vec<DeclId>, Vec<DeclId>, Vec<DeclId>) {
        let exceptions = stay.iter().flat_map(|n| {
            let ids = self.named(from, n);
            let is_function =
                |&&d: &&DeclId| self.ast.decls.get(d).kind().is_function() && self.independent(d);
            assert!(ids.iter().filter(is_function).count() <= 1, "name one overload in stay {n}");
            ids
        });
        let (retained, mut plain): (Vec<_>, Vec<_>) = exceptions.partition(|&d| {
            self.ast.spec_info(d).is_some() || self.ast.partial_spec_info(d).is_some()
        });
        if !there.is_empty() {
            plain.extend(
                self.below(from)
                    .into_iter()
                    .filter(|&d| there.contains(&name_of(&self.names, self.ast, d))),
            );
        }
        let mut open = names.map_or_else(
            || {
                if there.is_empty() {
                    self.entries(
                        self.firsts()
                            .filter(|&d| self.is_namespace(d) && self.names.decl_key(d) == from),
                    )
                } else {
                    self.of(from)
                }
            },
            |names| names.iter().flat_map(|n| self.named(from, n)).collect(),
        );
        let mut picked = Vec::new();
        let mut stays = Vec::new();
        while let Some(d) = open.pop() {
            if plain.contains(&d) || retained.contains(&d) {
                continue;
            }
            let path = self.names.decl_key(d);
            let inside = |&s: &DeclId| {
                self.scope(s).is_some_and(|s| {
                    s.strip_prefix(&path).is_some_and(|r| r.is_empty() || r.starts_with("::"))
                })
            };
            let destination = || format!("{to}{}", path.strip_prefix(from).unwrap());
            // On the way back, declarations already in the destination
            // before the edit do not move. Open their enclosing namespaces
            // even if those namespaces have no counterpart at the other end.
            if !there.is_empty()
                && self.is_namespace(d)
                && (self.has_namespace(&destination()) || plain.iter().any(inside))
            {
                open.extend(self.of(&path));
            } else {
                // Only strict descendants of a selected namespace are
                // exceptions. A stayed member of a list was skipped above.
                if self.is_namespace(d) {
                    stays.extend(plain.iter().copied().filter(inside));
                }
                picked.push(d);
            }
        }
        picked.sort_unstable();
        picked.dedup();
        (picked, stays, retained)
    }
}

#[derive(Debug)]
enum MoveIssue {
    Refused(DeclIdentityMoveError),
    MissingOwner(String),
}

fn outcome_of(fe: &FrontEnd<'_, '_>, map: &Map) -> Result<UnitOutcome, MoveIssue> {
    let path = |s: &'static str| -> Vec<&'static str> { s.split("::").collect() };
    // The paths live as long as the test.
    let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
    Ok(match map {
        Map::Identity => unit_outcome(fe, OutcomeMap::Identity),
        Map::Rename { from, to } => {
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            unit_outcome(fe, OutcomeMap::Namespace(rename))
        }
        Map::Move { from, to, names, stay, there } => {
            let members = Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) };
            let (picked, stays, retained) = members.moved(from, to, names.as_deref(), stay, there);
            if let Some(names) = names
                && let Some(name) = members.missing_owner(from, names, &picked)
            {
                return Err(MoveIssue::MissingOwner(name));
            }
            let (from, to) = (path(leak(from)), path(leak(to)));
            let rename = NamespaceRename { from: &from, to: &to };
            let m = DeclIdentityMove::with_stays(fe.ast, fe.sm, rename, &picked, &stays, &retained)
                .map_err(MoveIssue::Refused)?;
            unit_outcome(fe, OutcomeMap::Move(&m))
        }
    })
}

/// One side of a pair as a command line. Without a `directory` the main
/// file is an absolute path.
#[derive(Clone, Debug)]
struct Input {
    line: Vec<String>,
    directory: Option<PathBuf>,
}

/// The two inputs of the pair `dir`, whose `expect` file is `e`.
fn inputs(dir: &Path, e: &Expect) -> (Input, Input) {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let main = read("main");
    let args = match (&main, read("args")) {
        (Some(_), Some(args)) => args.split_whitespace().map(str::to_owned).collect(),
        (Some(_), None) => vec!["-std=c++23".to_owned()],
        (None, _) => vec!["-std=c++20".to_owned()],
    };
    let input = |name: &str, more: &[String]| {
        let mut line = vec!["-fsyntax-only".to_owned()];
        line.extend(args.iter().chain(&e.args).chain(more).cloned());
        let directory = main.is_some().then(|| dir.join(name));
        line.push(match &main {
            Some(main) => main.trim().to_owned(),
            None => dir.join(name).with_extension("cpp").to_str().unwrap().to_owned(),
        });
        Input { line, directory }
    };
    (input("before", &[]), input("after", &e.after_args))
}

fn expect_of(dir: &Path) -> Expect {
    parse_expect(&std::fs::read_to_string(dir.join("expect")).unwrap(), false)
}

/// A system header that the host lacks: the pair says nothing here.
#[derive(Debug)]
struct Lacks(String);

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { out.extend(files(&p)) } else { out.push(p) }
    }
    out
}

/// The header the message says is not found, when a file of the side
/// includes it as `<...>` and no file of the side can be meant.
fn system_header(message: &str, dir: &Path) -> Option<String> {
    let name = message.strip_prefix('\'')?.split_once("' file not found")?.0;
    let files = files(dir);
    let written = format!("<{name}>");
    let included = files.iter().any(|f| {
        std::fs::read_to_string(f).unwrap().lines().any(|l| {
            let l = l.trim_start();
            l.starts_with('#') && l.contains("include") && l.contains(&written)
        })
    });
    (included && !files.iter().any(|f| f.ends_with(name))).then(|| name.to_owned())
}

fn side(input: &Input, map: &Map) -> Result<Side, Lacks> {
    Ok(try_side(input, map)?.unwrap_or_else(|e| panic!("the move is refused: {e:?}")))
}

fn try_side(input: &Input, map: &Map) -> Result<Result<Side, MoveIssue>, Lacks> {
    let mut options = FrontEndOptions::default();
    options.working_directory.clone_from(&input.directory);
    // A closure's name holds its file's path.
    let main = Path::new(input.line.last().unwrap()).parent().unwrap();
    let dir = format!("{}/", input.directory.as_deref().unwrap_or(main).display());
    let report = run_front_end("kiln++", &input.line, options, |fe| {
        let outcome = outcome_of(fe, map)?;
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let names = outcome
            .rows
            .values()
            .chain(&outcome.unkeyed)
            .map(|r| (r.decl.index(), name_of(&names, fe.ast, r.decl).replace(&dir, "")))
            .collect();
        let (target, unnamed_in_source) = match map {
            Map::Move { from, to, names: _, stay, there: _ } => {
                let members = Members { ast: fe.ast, names: AstNames::for_keys(fe.ast, fe.sm) };
                let unnamed = !stay.is_empty()
                    && members.firsts().any(|d| {
                        fe.ast.is_anonymous_namespace(d)
                            && members.scope(d).is_some_and(|s| {
                                s.strip_prefix(from)
                                    .is_some_and(|r| r.is_empty() || r.starts_with("::"))
                            })
                    });
                (members.held(to), unnamed)
            }
            Map::Identity | Map::Rename { from: _, to: _ } => (Vec::new(), false),
        };
        Ok(Side { outcome, names, target, unnamed_in_source, directory: input.directory.clone() })
    })
    .unwrap();
    if let (Some(e), Some(dir)) = (&report.first_error, &input.directory)
        && let Some(header) = system_header(&e.message, dir)
    {
        return Err(Lacks(header));
    }
    assert_eq!(report.errors, 0, "{:?} in {input:?}", report.first_error);
    Ok(report.value.unwrap())
}

fn verdict_text(v: RowVerdict) -> String {
    match v {
        RowVerdict::Equal => "equal".to_owned(),
        RowVerdict::EqualInCore(Components { position, name_text, spelled_text }) => {
            let mut s = "equal-in-core".to_owned();
            for (differs, name) in
                [(position, "position"), (name_text, "name_text"), (spelled_text, "spelled_text")]
            {
                if differs {
                    let _ = write!(s, " {name}");
                }
            }
            s
        }
        RowVerdict::Different => "different".to_owned(),
        RowVerdict::Unknown(_, r) => format!("unknown {r}"),
        RowVerdict::Added => "added".to_owned(),
        RowVerdict::Removed => "removed".to_owned(),
        RowVerdict::LiveOnOneSide => "live-on-one-side".to_owned(),
        RowVerdict::NotCompared => "not-compared".to_owned(),
    }
}

const fn unit_text(v: UnitVerdict) -> &'static str {
    match v {
        UnitVerdict::Equal => "equal",
        UnitVerdict::EqualInCore => "equal-in-core",
        UnitVerdict::Unknown(_) => "unknown",
        UnitVerdict::Different => "different",
    }
}

/// The rows of a comparison as (name, verdict, live), sorted. `swap` reads
/// a comparison made in the other order.
fn rows(c: &Comparison, before: &Side, after: &Side, swap: bool) -> Vec<(String, String, bool)> {
    let mut out: Vec<_> = c
        .rows
        .iter()
        .map(|p| {
            let (b, a) = if swap { (p.after, p.before) } else { (p.before, p.after) };
            let name = match (b, a) {
                (Some(b), _) => &before.names[&b.index()],
                (None, Some(a)) => &after.names[&a.index()],
                (None, None) => unreachable!("a row of neither side"),
            };
            let verdict = match p.verdict {
                RowVerdict::Added if swap => RowVerdict::Removed,
                RowVerdict::Removed if swap => RowVerdict::Added,
                v => v,
            };
            (name.clone(), verdict_text(verdict), p.live)
        })
        .collect();
    out.sort();
    out
}

/// The names of the entities that `before` has from outside its directory.
fn foreign(before: &Side) -> BTreeSet<&str> {
    let rows = before.outcome.rows.values().chain(&before.outcome.unkeyed);
    rows.filter(|r| before.is_foreign(r.decl))
        .map(|r| before.names[&r.decl.index()].as_str())
        .collect()
}

/// What differs from the `expect` file, one line each.
fn check(
    e: &Expect,
    c: &Comparison,
    rows: &[(String, String, bool)],
    foreign: &BTreeSet<&str>,
) -> String {
    let mut wrong = String::new();
    let unit = c.unit;
    let order = verdict_text(c.init_order);
    if e.init_order != order {
        let _ = writeln!(wrong, "init-order {order}, expected {}", e.init_order);
    }
    if e.non_live_unequal != c.non_live_unequal {
        let _ = writeln!(wrong, "non-live-unequal {}", c.non_live_unequal);
    }
    if e.unit != unit_text(unit) {
        let _ = writeln!(wrong, "unit {} ({unit:?}), expected {}", unit_text(unit), e.unit);
    }
    // A return type can change the key without changing the printed name.
    let both_directions = |name: &str| {
        let has = |v: &str| e.lines.iter().any(|l| l.name == name && l.verdict == v);
        has("added") && has("removed")
    };
    let mut used = vec![false; e.lines.len()];
    for (name, verdict, live) in rows {
        let may_be_unknown = verdict.starts_with("unknown ") && foreign.contains(name.as_str());
        let as_found = may_be_unknown || verdict == "not-compared";
        let both = e.lines.iter().any(|l| is_named(name, &l.name) && both_directions(&l.name));
        let mut expected = if as_found && !both { verdict } else { "equal" };
        for (l, used) in e.lines.iter().zip(&mut used).filter(|(l, _)| is_named(name, &l.name)) {
            // Each stated verdict needs a matching row. A liveness
            // expectation still applies to every row of that name.
            if both_directions(&l.name) && l.verdict != "not-live" && l.verdict != *verdict {
                continue;
            }
            *used = true;
            if l.verdict == "not-live" {
                expected = verdict;
                if *live {
                    let _ = writeln!(wrong, "live {name}");
                }
            } else {
                expected = &l.verdict;
            }
        }
        if expected != verdict {
            let _ = writeln!(wrong, "{verdict} {name}\n    expected {expected}");
        }
    }
    for (l, _) in e.lines.iter().zip(used).filter(|(_, used)| !used) {
        let _ = writeln!(wrong, "no row for: {} {}", l.verdict, l.name);
    }
    wrong
}

#[test]
fn a_shared_printed_name_requires_both_directions() {
    let c = Comparison {
        unit: UnitVerdict::Different,
        rows: Vec::new(),
        non_live_unequal: 0,
        init_order: RowVerdict::Equal,
    };
    let rows = ["added", "removed"].map(|v| ("f()".to_owned(), v.to_owned(), true));
    let expect = |lines: &str| parse_expect(&format!("identity\nunit different\n{lines}"), false);
    let foreign = BTreeSet::new();
    for (i, (first, second)) in [("added", "removed"), ("removed", "added")].into_iter().enumerate()
    {
        let both = expect(&format!("{first} f()\n{second} f()"));
        assert!(check(&both, &c, &rows, &foreign).is_empty());
        let missing = check(&both, &c, &rows[i..=i], &foreign);
        assert!(missing.contains(&format!("no row for: {second} f()")), "{missing}");
        let one = expect(&format!("{first} f()"));
        let mismatch = check(&one, &c, &rows, &foreign);
        assert!(mismatch.contains(&format!("{second} f()\n    expected {first}")), "{mismatch}");
    }
}

#[test]
fn a_shared_printed_name_checks_each_additional_verdict() {
    let c = Comparison {
        unit: UnitVerdict::Different,
        rows: Vec::new(),
        non_live_unequal: 0,
        init_order: RowVerdict::Equal,
    };
    let row = |v: &str| ("f()".to_owned(), v.to_owned(), true);
    let directions = [row("added"), row("removed")];
    let foreign = BTreeSet::from(["f()"]);
    let expect = |lines: &str| parse_expect(&format!("identity\nunit different\n{lines}"), false);
    for v in ["different", "equal"] {
        let rows = [row("added"), row("removed"), row(v)];
        for lines in
            [format!("{v} f()\nadded f()\nremoved f()"), format!("removed f()\nadded f()\n{v} f()")]
        {
            let e = expect(&lines);
            let missing = check(&e, &c, &directions, &foreign);
            assert!(missing.contains(&format!("no row for: {v} f()")), "{lines}: {missing}");
            assert_eq!(check(&e, &c, &rows, &foreign), "", "{lines}");
        }
    }
    let both = expect("added f()\nremoved f()");
    for v in ["not-compared", "unknown X"] {
        let rows = [row("added"), row("removed"), row(v)];
        let unexpected = check(&both, &c, &rows, &foreign);
        assert!(unexpected.contains(&format!("{v} f()\n    expected equal")), "{unexpected}");
    }
}

/// The pairs of which [`model_objects`] holds though their IR is the same.
const MODEL_ALARMS: &[&str] = &[];

/// Whether two units have equal sequences, and the model of what their order
/// changes is sure of both and says that they differ. That is an alarm if the
/// units have equal rows.
fn model_objects(before: &UnitOutcome, after: &UnitOutcome) -> bool {
    let (one, two) = (before.order, after.order);
    let is_known = |s| matches!(s, RowState::Digest(_));
    is_known(one.sequence)
        && one.sequence == two.sequence
        && is_known(one.effects)
        && is_known(two.effects)
        && one.effects != two.effects
}

/// (P, P') as the file says, and (P', P) under the inverse map mirrored, or
/// as the `reverse` lines of the file say.
/// The reason of an unknown pair is the earlier side's, so the mirrored
/// one can carry another.
fn pair(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    let (p, q) = inputs(dir, e);
    let before = match try_side(&p, &e.map)? {
        Err(MoveIssue::MissingOwner(name)) => {
            return Ok(format!("member list names {name} without its owner\n"));
        }
        Err(MoveIssue::Refused(error)) => Err(error),
        Ok(before) => Ok(before),
    };
    if let Some(reason) = e.unit.strip_prefix("refused ") {
        assert!(e.lines.is_empty() && e.reverse.is_none(), "a refused move has no rows");
        let error = before.expect_err("expected a refused move");
        eprintln!("{}: {error:?}", dir.display());
        let printed = format!("{error:?}");
        let variant = printed.split(['(', ' ', '{']).next().unwrap();
        assert_eq!(reason, variant, "expected {reason}, got {error:?}");
        if let DeclIdentityMoveError::DestinationCollision { kind, .. } = error {
            assert_eq!(kind, DestinationCollisionKind::Clash);
        }
        side(&q, &Map::Identity)?;
        return Ok(String::new());
    }
    let before = before.unwrap_or_else(|e| panic!("the move is refused: {e:?}"));
    let after = side(&q, &Map::Identity)?;
    let forward = compare(&before.outcome, &after.outcome);
    let found = rows(&forward, &before, &after, false);
    let mut wrong = check(e, &forward, &found, &foreign(&before));
    // With other rows the two are other programs, and the model may differ.
    let same_rows = matches!(forward.unit, UnitVerdict::Equal | UnitVerdict::EqualInCore);
    if same_rows && model_objects(&before.outcome, &after.outcome) {
        let name = dir.file_name().unwrap().to_str().unwrap();
        println!("model alarm: {name}");
        if forward.unit == UnitVerdict::Equal {
            // The sequence is right, or the IR differs and it lacks something.
            wrong += &ir_difference(&ir_of(&p)?, &ir_of(&q)?, &e.map);
        }
        if !MODEL_ALARMS.contains(&name) {
            let _ = writeln!(wrong, "the order model differs, and the sequences are equal");
        }
    }
    // Shown with `--nocapture`, and beside what is wrong.
    println!(
        "{}: live and unknown: {} before, {} after",
        dir.file_name().unwrap().display(),
        before.outcome.live_unknown(),
        after.outcome.live_unknown()
    );
    let (first, second) = if let Some(inverse) = e.map.inverse(&before, &forward) {
        (side(&q, &inverse)?, side(&p, &Map::Identity)?)
    } else {
        (after, before)
    };
    let backward = compare(&first.outcome, &second.outcome);
    if let Some(reverse) = &e.reverse {
        let found = rows(&backward, &second, &first, true);
        for l in check(reverse, &backward, &found, &foreign(&second)).lines() {
            let _ = writeln!(wrong, "the other order: {l}");
        }
        return Ok(wrong);
    }
    let plain = |rows: Vec<(String, String, bool)>| -> Vec<(String, String, bool)> {
        let word = |v: String| if v.starts_with("unknown") { "unknown".to_owned() } else { v };
        rows.into_iter().map(|(n, v, l)| (n, word(v), l)).collect()
    };
    let mirrored = plain(rows(&backward, &second, &first, true));
    let found = plain(found);
    let same_unit = unit_text(backward.unit) == unit_text(forward.unit)
        && backward.init_order == forward.init_order
        && backward.non_live_unequal == forward.non_live_unequal;
    if !same_unit || mirrored != found {
        let _ = writeln!(wrong, "the other order: {:?}", backward.unit);
        for r in mirrored.iter().filter(|r| !found.contains(r)) {
            let _ = writeln!(wrong, "    only there: {r:?}");
        }
        for r in found.iter().filter(|r| !mirrored.contains(r)) {
            let _ = writeln!(wrong, "    only here: {r:?}");
        }
    }
    Ok(wrong)
}

/// (P, P) is equal wherever it is known, and two runs give the same bytes.
fn itself(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    let (p, _) = inputs(dir, e);
    let (one, two) = (side(&p, &Map::Identity)?, side(&p, &Map::Identity)?);
    let mut wrong = String::new();
    if one.outcome.to_bytes() != two.outcome.to_bytes() {
        let _ = writeln!(wrong, "two runs differ");
    }
    let c = compare(&one.outcome, &two.outcome);
    for (name, verdict, _) in rows(&c, &one, &two, false) {
        if !["equal", "not-compared"].contains(&verdict.as_str())
            && !verdict.starts_with("unknown ")
        {
            let _ = writeln!(wrong, "{verdict} {name}");
        }
    }
    if c.unit == UnitVerdict::Different {
        let _ = writeln!(wrong, "unit different");
    }
    Ok(wrong)
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The LLVM IR of a side at `-O0`, before any pass, without debug
/// information. The name of the side is not in it.
fn ir_of(input: &Input) -> Result<String, Lacks> {
    let (_, unit) = input.line.split_first().unwrap();
    let mut line: Vec<String> =
        ["-S", "-emit-llvm", "-O0", "-Xclang", "-disable-llvm-passes", "-w", "-o", "-"]
            .map(str::to_owned)
            .to_vec();
    if let Some(dir) = &input.directory {
        line.push(format!("-working-directory={}", dir.display()));
    }
    line.extend(unit.iter().cloned());
    let (out, err) = (Captured::default(), Captured::default());
    let status = std::thread::scope(|s| {
        let run = || {
            let io = Io {
                stdout: Box::new(out.clone()),
                stderr: SharedWriter::new(err.clone()),
                stdin: Box::new(std::io::empty()),
            };
            kiln_driver::run(&line, io)
        };
        let thread = std::thread::Builder::new().stack_size(stack_size_of(&line));
        thread.spawn_scoped(s, run).unwrap().join().unwrap()
    });
    let text = |c: &Captured| String::from_utf8_lossy(&c.0.lock().unwrap()).into_owned();
    if status != 0 {
        let message = text(&err);
        let lacks = message.lines().find_map(|l| {
            let (_, m) = l.split_once("error: ")?;
            system_header(m, input.directory.as_deref()?)
        });
        return lacks.map_or_else(|| panic!("no IR for {line:?}\n{message}"), |h| Err(Lacks(h)));
    }
    let main = Path::new(input.line.last().unwrap());
    let ir = text(&out);
    Ok(match &input.directory {
        Some(dir) => ir.replace(dir.to_str().unwrap(), "side"),
        None => ir.replace(main.file_name().unwrap().to_str().unwrap(), "side.cpp"),
    })
}

/// The unit of a pair that is equal has equal LLVM IR under the map. One
/// that is equal in core has a position or a spelling in its IR that
/// changed: it is not compared. Compare the IR items and then the order
/// of their definitions. A pair marked `ir differs` must differ in its items.
fn ir_agrees(dir: &Path, e: &Expect) -> Result<String, Lacks> {
    if e.ir_differs {
        assert_ne!(e.unit, "equal");
        let (p, q) = inputs(dir, e);
        let found = ir_difference(&ir_of(&p)?, &ir_of(&q)?, &e.map);
        return Ok(if found.is_empty() { "the IR is the same".to_owned() } else { String::new() });
    }
    if e.unit != "equal" {
        if e.unit == "equal-in-core" {
            let _ = writeln!(
                std::io::stderr(),
                "IR not compared: {} is equal in core only",
                dir.file_name().unwrap().display()
            );
        }
        return Ok(String::new());
    }
    let (p, q) = inputs(dir, e);
    let (before, after) = (ir_of(&p)?, ir_of(&q)?);
    let mut out = ir_difference(&before, &after, &e.map);
    // Only equal sequences make a unit equal, and they claim the order of
    // the definitions too.
    out.push_str(&order_difference(&before, &after, &e.map));
    Ok(out)
}

/// What differs in two IR texts when the names of the first are changed as
/// the map says. Two symbols of one side that this gives one name could
/// stand for each other, so that is a difference too.
fn ir_difference(before: &str, after: &str, map: &Map) -> String {
    let (names, as_it_is) = path_map(map).map_or((ir::Names::Same, ir::Names::Same), |moved| {
        let same = ir::Moved(Rc::new(|path, _| path.to_owned()));
        (ir::Names::Moved(moved), ir::Names::Moved(same))
    });
    let (before, after) = (ir::items(before, &names), ir::items(after, &as_it_is));
    let mut out = String::new();
    for (side, items) in [("before", &before), ("after", &after)] {
        let mut by_name: BTreeMap<&str, &str> = BTreeMap::new();
        for i in items.iter().filter(|i| !i.unnamed && i.name.starts_with(['@', '$', '%'])) {
            if let Some(other) = by_name.insert(&i.compared_name, &i.name) {
                let _ = writeln!(out, "IR: {other} and {} are one name {side} the edit", i.name);
            }
        }
    }
    if let Some(d) = ir::difference(&before, &after) {
        let _ = writeln!(out, "IR: {d}");
    }
    out
}

/// The functions that an IR text defines and the variables, each in its
/// order, by the names that [`ir_difference`] compares. What has a number for
/// a name is not in them.
fn defined_in_order(ir: &str, map: Option<&Map>) -> [Vec<String>; 2] {
    let path = map.and_then(path_map).unwrap_or_else(|| ir::Moved(Rc::new(|p, _| p.to_owned())));
    let items = ir::items(ir, &ir::Names::Moved(path));
    let names = |defines: fn(&str) -> bool| {
        let defined = items.iter().filter(|i| !i.unnamed && defines(&i.text));
        defined.map(|i| i.compared_name.clone()).collect()
    };
    let is_variable = |text: &str| {
        text.starts_with('@') && !text.split(' ').any(|w| w == "external" || w == "extern_weak")
    };
    [names(|text| text.starts_with("define ")), names(is_variable)]
}

/// Whether two IR texts with the same items define them in another order.
fn order_difference(before: &str, after: &str, map: &Map) -> String {
    let (before, after) = (defined_in_order(before, Some(map)), defined_in_order(after, None));
    let mut out = String::new();
    for (what, (b, a)) in ["functions", "variables"].iter().zip(before.iter().zip(&after)) {
        if let Some(i) = (0..b.len().max(a.len())).find(|&i| b.get(i) != a.get(i)) {
            let _ = writeln!(
                out,
                "IR: {what} in another order: {:?} became {:?} at {i}",
                b.get(i),
                a.get(i)
            );
        }
    }
    out
}

#[test]
fn the_order_of_the_definitions_in_ir_is_seen() {
    let dir = scratch::scratch("outcome-define-order");
    let p = dir.join("unit.cpp");
    let ir = |text: &str| {
        std::fs::write(&p, text).unwrap();
        ir_of(&alone(&p, &[])).unwrap()
    };
    for (what, one, two) in [
        ("functions", "void a() {} void b() {}", "void b() {} void a() {}"),
        ("variables", "int a = 1; int b = 2;", "int b = 2; int a = 1;"),
    ] {
        let (one, two) = (ir(one), ir(two));
        assert_eq!(ir_difference(&one, &two, &Map::Identity), "");
        assert_eq!(order_difference(&one, &one, &Map::Identity), "");
        let found = order_difference(&one, &two, &Map::Identity);
        assert!(found.contains(what) && found.lines().count() == 1, "{found}");
    }
}

/// The number in the name of an internal symbol does not count, and what the
/// symbol is does. The number in an external one counts.
#[test]
fn a_number_in_an_internal_name_alone_does_not_count_in_ir() {
    let dir = scratch::scratch("outcome-numbers");
    let p = dir.join("unit.cpp");
    let ir = |text: &str| {
        std::fs::write(&p, text).unwrap();
        ir_of(&alone(&p, &[])).unwrap()
    };
    let differs = |one: &str, two: &str| {
        assert_ne!(one, two);
        !ir_difference(one, two, &Map::Identity).is_empty()
    };
    let swap = |text: &str, x: &str, y: &str| {
        text.replace(x, "@swapped").replace(y, x).replace("@swapped", y)
    };
    // The names of two strings change places, and then only the uses do.
    let strings = ir("const char *a() { return \"0\"; } const char *b() { return \"1\"; }
                      const char *c() { return \"2\"; }");
    let (one, two) = ("@.str.1", "@.str.2");
    assert!(strings.contains(one) && strings.contains(two), "{strings}");
    assert!(!differs(&strings, &swap(&strings, one, two)));
    let (globals, bodies) = strings.split_at(strings.find("\ndefine").unwrap());
    assert!(differs(&strings, &format!("{globals}{}", swap(bodies, one, two))));
    // The ABI counts the two variables of one name.
    let statics = ir("inline int *f(bool b) {
                          if (b) { static int x = 1; return &x; }
                          static int x = 1; return &x;
                      }
                      int *g() { return f(true); }");
    let second = "@_ZZ1fbE1x_0";
    assert!(statics.contains(second), "{statics}");
    assert!(differs(&statics, &statics.replace(second, "@_ZZ1fbE1x_1")));
}

/// What the map of an `expect` file makes of a full path in the IR of the
/// first side.
fn path_map(map: &Map) -> Option<ir::Moved> {
    let (from, to, names, stay) = match map {
        Map::Identity => return None,
        Map::Rename { from, to } => (from, to, None, &[][..]),
        Map::Move { from, to, names, stay, there: _ } => (from, to, names.as_deref(), &stay[..]),
    };
    assert!(!from.is_empty() && !to.is_empty(), "a map of the global namespace");
    let read = |list: &[String]| -> Vec<Named> {
        list.iter().flat_map(|text| Named::read(from, text)).collect()
    };
    let (names, stay) = (names.map(read), read(stay));
    let (from, to) = (from.clone(), to.clone());
    Some(ir::Moved(Rc::new(move |path, types| {
        let is_in = |list: &[Named]| list.iter().any(|n| n.holds(path, types));
        match ir::Moved::below(path, &from) {
            Some(rest) if names.as_deref().is_none_or(is_in) && !is_in(&stay) => {
                format!("{to}{rest}")
            }
            Some(_) | None => path.to_owned(),
        }
    })))
}

/// A declaration that a move names, as a path of a mangled name.
#[derive(Debug)]
struct Named {
    path: String,
    /// The codes of the parameters' types, when the name has parameters.
    parameters: Option<String>,
}

impl Named {
    /// What `text` names in `from`. An operator with one symbol and two
    /// codes gives both. What cannot be told apart in a mangled name by this
    /// reading is refused: a guess could hide a difference.
    fn read(from: &str, text: &str) -> Vec<Self> {
        let text = text.replace("(anonymous namespace)", "_GLOBAL__N_1");
        let word = |s: &str| {
            !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        let (scope, last) = text.rsplit_once("::").map_or(("", &*text), |(s, l)| (s, l));
        let (last, parameters) = match last.split_once('(') {
            Some((name, types)) if word(name) && name != "operator" => {
                let types = types.strip_suffix(')').unwrap_or_else(|| panic!("{text:?}"));
                (name, Some(parameter_codes(types)))
            }
            Some(_) | None => (last, None),
        };
        let codes = match last.strip_prefix("operator") {
            Some(symbol) if !word(last) => operator_codes(symbol),
            Some(_) | None => vec![last.to_owned()],
        };
        let is_read = scope.split("::").all(|c| scope.is_empty() || word(c))
            && codes.iter().all(|c| word(c.trim_start_matches('\'')));
        assert!(is_read, "the IR check cannot read the name {text:?} of a move");
        let scope = if scope.is_empty() { from.to_owned() } else { format!("{from}::{scope}") };
        let one = |c| Self { path: format!("{scope}::{c}"), parameters: parameters.clone() };
        codes.into_iter().map(one).collect()
    }

    /// Whether `path` is this declaration or in it; `types` are those of a
    /// function.
    fn holds(&self, path: &str, types: Option<&str>) -> bool {
        let Some(rest) = ir::Moved::below(path, &self.path) else { return false };
        let Some(parameters) = &self.parameters else { return true };
        let plain = types.filter(|_| rest.is_empty() || rest.starts_with('['));
        plain.unwrap_or_else(|| panic!("the IR check cannot tell which overload {path} is of"))
            == parameters
    }
}

/// The codes of a parameter list of builtin types.
fn parameter_codes(list: &str) -> String {
    let code = |t: &str| match t {
        "" | "void" => "v",
        "bool" => "b",
        "char" => "c",
        "signed char" => "a",
        "unsigned char" => "h",
        "short" => "s",
        "unsigned short" => "t",
        "int" => "i",
        "unsigned int" => "j",
        "long" => "l",
        "unsigned long" => "m",
        "float" => "f",
        "double" => "d",
        other => panic!("the IR check cannot read the parameter type {other:?} of a move"),
    };
    list.split(',').map(|t| code(t.trim())).collect()
}

/// The components of a mangled name that `operator<symbol>` can be.
fn operator_codes(symbol: &str) -> Vec<String> {
    let codes: &[&str] = match symbol {
        "+" => &["pl", "ps"],
        "-" => &["mi", "ng"],
        "*" => &["ml", "de"],
        "&" => &["an", "ad"],
        "/" => &["dv"],
        "|" => &["or"],
        "<<" => &["ls"],
        ">>" => &["rs"],
        "==" => &["eq"],
        "!=" => &["ne"],
        "<" => &["lt"],
        ">" => &["gt"],
        "<=" => &["le"],
        ">=" => &["ge"],
        "<=>" => &["ss"],
        other => panic!("the IR check cannot read `operator{other}` of a move"),
    };
    codes.iter().map(|c| format!("'{c}")).collect()
}

fn pairs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    dirs
}

/// The exceptions apply only to the before/after verdicts. Self-comparison
/// and repeatability remain mandatory even for a listed pair.
fn not_yet(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in std::fs::read_to_string(root.join("not-yet.txt")).unwrap().lines() {
        let (name, reason) = line.split_once(" # ").expect("pair # reason");
        assert!(!reason.trim().is_empty(), "missing reason for {name}");
        assert!(names.insert(name.to_owned()), "duplicate {name} in not-yet.txt");
    }
    names
}

/// Whether a file of `dir` includes a header as `<...>` that is not in it.
fn needs_the_host(dir: &Path) -> bool {
    let files = files(dir);
    let includes = |f: &PathBuf| {
        std::fs::read_to_string(f).unwrap().lines().any(|l| {
            let name = l.trim_start().strip_prefix("#include <").and_then(|l| l.split_once('>'));
            name.is_some_and(|(name, _)| !files.iter().any(|f| f.ends_with(name)))
        })
    };
    files.iter().any(includes)
}

/// Runs every pair for both targets: what the compiler predeclares is not
/// the same, and no `expect` file says for which it is. The system headers
/// are the host's, and so is the target of a pair that includes them.
fn each(run: fn(&Path, &Expect) -> Result<String, Lacks>, check_expect: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    let dirs = pairs(&root);
    let listed = if check_expect { not_yet(&root) } else { BTreeSet::new() };
    let mut wrong = String::new();
    for name in &listed {
        if !dirs.iter().any(|d| d.file_name().unwrap() == name.as_str()) {
            let _ = writeln!(wrong, "no pair directory for {name} in not-yet.txt");
        }
    }
    let one = |target| for_target(target, &dirs, &listed, run, check_expect);
    std::thread::scope(|s| {
        let targets = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];
        for t in targets.map(|target| s.spawn(move || one(target))) {
            wrong.push_str(&t.join().unwrap());
        }
    });
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Runs every pair for `target`, without the literal table and with it, and
/// gives what is wrong. A pair gives its verdict when it does in both modes.
fn for_target(
    target: &str,
    dirs: &[PathBuf],
    listed: &BTreeSet<String>,
    run: fn(&Path, &Expect) -> Result<String, Lacks>,
    check_expect: bool,
) -> String {
    let mut wrong = String::new();
    let mut results = Vec::new();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(dir.join("expect")).unwrap();
        let pending = listed.contains(name);
        let (host, mut met) = (needs_the_host(dir), true);
        for (mode, table) in [("plain", false), ("table", true)] {
            let mut e = parse_expect(&text, table);
            if !host {
                e.args.push(format!("--target={target}"));
            }
            match caught(run, dir, &e) {
                Ok(w) if w.is_empty() => {}
                Ok(w) => {
                    met = false;
                    if pending {
                        eprintln!("== {name} {target} {mode} (not yet)\n{w}");
                    } else {
                        let _ = writeln!(wrong, "== {name} {target} {mode}\n{w}");
                    }
                }
                Err(Lacks(header)) => {
                    met = false;
                    let _ = writeln!(
                        std::io::stderr(),
                        "SKIPPED {name} {target} {mode}: the host lacks <{header}>"
                    );
                }
            }
        }
        if met && pending {
            let _ = writeln!(wrong, "{target}: remove {name} from not-yet.txt");
        }
        results.push((name, met, pending));
    }
    if check_expect {
        for (label, prefix) in [("real", "real"), ("all", "")] {
            let group = results.iter().filter(|(name, _, _)| name.starts_with(prefix));
            let total = group.clone().count();
            let passed = group.clone().filter(|(_, ok, _)| *ok).count();
            let pending = group.filter(|(_, _, listed)| *listed).count();
            let _ = writeln!(
                std::io::stderr(),
                "{target} {label} pairs: {passed} of {total} give their expected verdict ({pending} listed as not yet)"
            );
        }
    }
    assert!(results.iter().any(|(_, met, _)| *met));
    wrong
}

/// What `run` finds, or its panic.
fn caught(
    run: fn(&Path, &Expect) -> Result<String, Lacks>,
    dir: &Path,
    e: &Expect,
) -> Result<String, Lacks> {
    std::panic::catch_unwind(|| run(dir, e)).unwrap_or_else(|p| {
        let message = p
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| p.downcast_ref::<&str>().copied())
            .unwrap_or("non-string payload");
        Ok(format!("panic: {message}"))
    })
}

#[test]
fn every_pair_has_its_verdicts_in_both_orders() {
    each(pair, true);
}

#[test]
fn every_unit_equals_itself_and_two_runs_agree() {
    each(itself, false);
}

#[test]
fn every_equal_pair_has_equal_ir() {
    each(ir_agrees, false);
}

/// The IR check itself: a move of `old::k` that also exchanges two
/// functions of namespaces that the map does not name.
#[test]
fn the_ir_check_keeps_the_other_namespaces() {
    let s = scratch::scratch("outcome-pair-namespaces");
    let unit = |f: &str, k: &str, call: &str| {
        format!(
            "namespace a {{ inline int g() {{ return 1; }} }}\n\
             namespace b {{ inline int g() {{ return 2; }} }}\n\
             namespace old {{ inline int f() {{ return {f}; }} }}\n\
             namespace {k} {{ inline void k() {{}} }}\n\
             int use() {{ {call}::k(); return old::f(); }}\n"
        )
    };
    let expect = "move old -> app: k\nunit equal\n";
    let write = |f: &str| {
        let before = unit("a::g() - b::g()", "old", "old");
        let after = unit(f, "app", "app");
        write_pair(&s, &[("expect", expect), ("before.cpp", &before), ("after.cpp", &after)]);
        ir_agrees(&s, &expect_of(&s)).unwrap()
    };
    assert_eq!(write("a::g() - b::g()"), "");
    assert!(write("b::g() - a::g()").contains("@_ZN3old1fEv: "));
}

/// What the IR check says of a pair of these texts, and whether the digest
/// has the verdicts of `expect` for it.
fn ir_check(name: &str, expect: &str, before: &str, after: &str) -> (String, bool) {
    let s = scratch::scratch(name);
    write_pair(&s, &[("expect", expect), ("before.cpp", before), ("after.cpp", after)]);
    let e = expect_of(&s);
    (ir_agrees(&s, &e).unwrap(), pair(&s, &e).unwrap().is_empty())
}

/// A move with a list of names moves those. What the edit makes of another
/// name of the two namespaces is a difference, and one that stays is none.
#[test]
fn the_ir_check_moves_only_the_names_of_a_list() {
    // `k` moves, and `use` names another entity: `old`'s, then `app`'s.
    let retargeted = |app: &str, old: &str, use_of: &str| {
        let unit = |k: &str, of: &str| {
            format!(
                "namespace app {{ {app} }}\nnamespace old {{ {old} }}\n\
                 namespace {k} {{ inline void k() {{}} }}\n{}\n",
                use_of.replace('K', k).replace("OF", of)
            )
        };
        (unit("old", "old"), unit("app", "app"))
    };
    let expect = "move old -> app: k\nunit equal\n";
    for (what, declared, use_of, symbol) in [
        ("call", "int g();", "int use() { K::k(); return OF::g(); }", "1gEv"),
        ("variable", "extern int v;", "int use() { K::k(); return OF::v; }", "1vE"),
        ("parameter", "struct S;", "void use(OF::S*) { K::k(); }", "@_Z3useP"),
        ("type", "struct S { int i; };", "OF::S s; void use() { K::k(); }", "::S"),
    ] {
        let (before, after) = retargeted(declared, declared, use_of);
        let (found, as_expected) = ir_check("outcome-pair-list", expect, &before, &after);
        assert!(found.starts_with("IR: ") && found.contains(symbol), "{what}: {found}");
        assert!(!as_expected, "{what}: the digest says equal");
    }
    // Both namespaces keep an `f`, and only `k` moves.
    let unit = |k: &str| {
        format!(
            "namespace old {{ inline int f() {{ return 1; }} }}\n\
             namespace app {{ inline int f() {{ return 2; }} }}\n\
             namespace {k} {{ inline void k() {{ static int n; ++n; }} }}\n\
             int use() {{ {k}::k(); return old::f() - app::f(); }}\n"
        )
    };
    let kept = ir_check("outcome-pair-list", expect, &unit("old"), &unit("app"));
    assert_eq!(kept, (String::new(), true));
    let crossed = unit("app").replace("old::f() - app::f()", "app::f() - old::f()");
    let (found, as_expected) = ir_check("outcome-pair-list", expect, &unit("old"), &crossed);
    assert!(found.contains("@_Z3usev: ") && !as_expected, "{found}");
}

/// A rename changes the prefix of a full path: a component of the same name
/// in another namespace is another one, whatever the lengths are.
#[test]
fn the_ir_check_renames_a_full_path() {
    for to in ["app", "newer"] {
        let unit = |a: &str, b: &str| {
            format!(
                "namespace a {{ namespace {a} {{ inline void k() {{}} }} }}\n\
                 namespace b {{ namespace old {{ int g(); }} namespace {to} {{ int g(); }} }}\n\
                 int use() {{ a::{a}::k(); return b::{b}::g(); }}\n"
            )
        };
        let expect = format!("rename a::old -> a::{to}\nunit equal\n");
        let check = |b| ir_check("outcome-pair-path", &expect, &unit("old", "old"), &unit(to, b));
        assert_eq!(check("old"), (String::new(), true), "{to}");
        let (found, as_expected) = check(to);
        assert!(found.contains("@_Z3usev: ") && !as_expected, "{to}: {found}");
    }
}

/// What a move leaves behind keeps its path, also one overload of several
/// and one in a nested namespace.
#[test]
fn the_ir_check_keeps_what_stays() {
    for (stay, declared, call, symbol) in [
        ("g", "int g();", "g()", "1gEv"),
        ("f(char)", "int f(char); int f(int);", "f('a')", "1fEc"),
        ("in::g()", "namespace in { int g(); }", "in::g()", "2in1gEv"),
    ] {
        let unit = |k: &str, of: &str| {
            format!(
                "namespace old {{ {declared} }}\nnamespace app {{ {declared} }}\n\
                 namespace {k} {{ inline void k() {{}} }}\n\
                 int use() {{ {k}::k(); return {of}::{call}; }}\n"
            )
        };
        let expect = format!("move old -> app\nstay {stay}\nunit equal\n");
        let s = scratch::scratch("outcome-pair-stays");
        let check = |of: &str| {
            let (before, after) = (unit("old", "old"), unit("app", of));
            write_pair(&s, &[("expect", &expect), ("before.cpp", &before), ("after.cpp", &after)]);
            ir_agrees(&s, &expect_of(&s)).unwrap()
        };
        assert_eq!(check("old"), "", "{stay}");
        let found = check("app");
        assert!(found.starts_with("IR: ") && found.contains(symbol), "{stay}: {found}");
    }
}

/// A name that the check cannot read or place is an error, not a guess.
#[test]
fn the_ir_check_refuses_a_name_it_cannot_read() {
    let map = |stay: &str| Map::Move {
        from: "old".to_owned(),
        to: "app".to_owned(),
        names: None,
        stay: vec![stay.to_owned()],
        there: Vec::new(),
    };
    let refused = |stay: &str, ir: &str| {
        let run = || ir_difference(ir, ir, &map(stay));
        std::panic::catch_unwind(run).is_err()
    };
    let plain = "declare void @_ZN3old1fEc()\n";
    for stay in ["Box<int>", "f(Box)", "operator()", "f(char", ""] {
        assert!(refused(stay, plain), "{stay}");
    }
    assert!(!refused("f(char)", plain));
    // The parameters of a template's specialization follow its result, and
    // a type has none.
    assert!(refused("f(char)", "declare void @_ZN3old1fIiEEvc()\n"));
    assert!(refused("f(char)", "%\"struct.old::f\" = type { i8 }\n"));
}

#[test]
fn the_ir_check_refuses_two_symbols_with_one_name() {
    let ir = "define void @_ZN3old1fEv() {\n  ret void\n}\n\
              define void @_ZN3app1fEv() {\n  ret void\n}\n";
    let map = |to: &str| Map::Move {
        from: "old".to_owned(),
        to: to.to_owned(),
        names: None,
        stay: Vec::new(),
        there: Vec::new(),
    };
    assert_eq!(ir_difference(ir, &ir.replace("3old", "5other"), &map("other")), "");
    let one = "@_ZN3old1fEv and @_ZN3app1fEv are one name before the edit";
    assert!(ir_difference(ir, ir, &map("app")).contains(one));
    let rename = Map::Rename { from: "old".to_owned(), to: "app".to_owned() };
    assert!(ir_difference(ir, ir, &rename).contains("are one name before the edit"));
}

/// Writes the files of a pair of directories.
fn write_pair(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

/// A pair is skipped for a system header that the host lacks, and for no
/// other header.
#[test]
fn a_pair_without_its_system_header_is_skipped() {
    let s = scratch::scratch("outcome-pair-lacks");
    let text = "#include <no-host-has-this.h>\nint f() { return 1; }\n";
    let expect = "identity\nunit equal\n";
    let pair_of = |text| {
        [("main", "a.cpp"), ("expect", expect), ("before/a.cpp", text), ("after/a.cpp", text)]
    };
    write_pair(&s, &pair_of(text));
    assert_eq!(pair(&s, &expect_of(&s)).unwrap_err().0, "no-host-has-this.h");
    // The pair's own mistake: a header it has, in a place not searched.
    write_pair(&s, &[("before/ro/no-host-has-this.h", "")]);
    assert!(std::panic::catch_unwind(|| pair(&s, &expect_of(&s))).is_err());
    let own = "#include \"no-host-has-this-either.h\"\nint f() { return 1; }\n";
    write_pair(&s, &pair_of(own));
    assert!(std::panic::catch_unwind(|| pair(&s, &expect_of(&s))).is_err());
}

/// A specialization that stays keeps its name under the map, so it has no
/// partner where the template moved with it.
#[test]
fn a_move_can_leave_a_specialization_behind() {
    let s = scratch::scratch("outcome-pair-stay");
    let text = "namespace old { template<class T> int size(T v) { return v; } }\n\
                int one() { return old::size(1); }\nint two() { return old::size('c'); }\n";
    let after = text.replace("old", "app");
    let files = [("main", "a.cpp"), ("before/a.cpp", text), ("after/a.cpp", &after)];
    write_pair(&s, &files);
    write_pair(&s, &[("expect", "move old -> app: size\nunit equal\n")]);
    assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "");
    let expect = "move old -> app: size\nstay size<int>\nunit different\ndifferent one\n\
                  removed old::size<int>\nadded app::size<int>\n";
    write_pair(&s, &[("expect", expect)]);
    assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "");
}

/// Plain declarations can stay while the rest of their namespace moves,
/// also one inside a nested namespace.
#[test]
fn a_move_can_leave_plain_declarations_behind() {
    let s = scratch::scratch("outcome-pair-stay-plain");
    let text = "namespace old {\nstruct Stays { int a; };\nstruct Moves { int b; };\n\
                int f(Stays s) { return s.a; }\nint f(Moves m) { return m.b; }\n\
                namespace detail { int g() { return 1; } int h() { return 2; } }\n}\n\
                int use(old::Stays s, old::Moves m) \
                { return old::f(s) + old::f(m) + old::detail::g() + old::detail::h(); }\n";
    let after = "namespace old {\nstruct Stays { int a; };\n\
                 namespace detail { int g() { return 1; } }\n}\n\
                 namespace app {\nstruct Moves { int b; };\n\
                 int f(old::Stays s) { return s.a; }\nint f(Moves m) { return m.b; }\n\
                 namespace detail { int h() { return 2; } }\n}\n\
                 int use(old::Stays s, app::Moves m) \
                 { return app::f(s) + app::f(m) + old::detail::g() + app::detail::h(); }\n";
    write_pair(&s, &[("main", "a.cpp"), ("before/a.cpp", text), ("after/a.cpp", after)]);
    let rows = "unit unknown\nequal old::Stays\nequal old::Moves\n";
    for (map, rows) in [
        ("move old -> app\nstay Stays, detail::g", rows),
        ("move old -> app: Moves, f, detail::h\nstay Stays", rows),
        ("move old -> app: Moves, f, detail\nstay detail::g()", rows),
    ] {
        write_pair(&s, &[("expect", &format!("{map}\n{rows}"))]);
        assert_eq!(pair(&s, &expect_of(&s)).unwrap(), "", "{map}");
    }
}

#[test]
fn moving_an_unnamed_stayer_changes_the_sequence_and_any_live_use() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    for suffix in ["", "-live"] {
        let dir = root.join(format!("move-stay-unnamed-violated{suffix}"));
        let e = expect_of(&dir);
        let (p, q) = inputs(&dir, &e);
        let before = side(&p, &e.map).unwrap().outcome;
        let mut after = side(&q, &Map::Identity).unwrap().outcome;
        let actual = compare(&before, &after);
        assert_ne!(before.order.sequence, after.order.sequence);
        // Isolate the rows. The unused local alone cannot decide the unit.
        after.order.sequence = before.order.sequence;
        let rows_only = compare(&before, &after);
        if suffix.is_empty() {
            assert!(only_order_differs(&actual));
            assert_eq!(rows_only.unit, UnitVerdict::Equal);
        } else {
            assert_eq!(actual.unit, UnitVerdict::Different);
            assert_eq!(rows_only.unit, UnitVerdict::Different);
        }
    }
}

/// The macros of the generated pairs, and the names they can make.
const MADE: &str = "\
#define S2(x) #x
#define S(x) S2(x)
#define C2(x, y) x##y
#define C(x, y) C2(x, y)
#define ID(x) x
#define W(x) C(L, x)
#define Q(...) #__VA_OPT__(__VA_ARGS__)
void v(...);
extern int a, b, a1, b2, aa, bb, a100, b100, a2000, a0, b0;
";

/// Expressions of at most three levels over the tokens and macros of
/// interest, as (before, after): the edit changes each written token and no
/// builtin macro. All of two levels; at the third one operand of two is a
/// single token.
fn made_expressions() -> Vec<(String, String)> {
    type Pair = (String, String);
    let one = |f: &str, x: &Pair| (format!("{f}({})", x.0), format!("{f}({})", x.1));
    let two = |f: &str, x: &Pair, y: &Pair| {
        let with = |x: &str, y: &str| {
            if f.is_empty() { format!("{x} {y}") } else { format!("{f}({x}, {y})") }
        };
        (with(&x.0, &y.0), with(&x.1, &y.1))
    };
    let tokens: Vec<Pair> = [
        ("__LINE__", "__LINE__"),
        ("__FILE__", "__FILE__"),
        ("__INCLUDE_LEVEL__", "__INCLUDE_LEVEL__"),
        ("__COUNTER__", "__COUNTER__"),
        ("a", "b"),
        ("1", "2"),
        ("\"x\"", "\"y\""),
        ("L", "U"),
        ("u8", "u"),
        ("", ""),
    ]
    .map(|(x, y)| (x.to_owned(), y.to_owned()))
    .to_vec();
    let mut all = tokens.clone();
    for level in [2, 3] {
        let last = all.clone();
        for x in &last {
            all.extend(["S", "S2", "ID", "W", "Q"].iter().map(|f| one(f, x)));
            for y in &tokens {
                for f in ["C", "C2", ""] {
                    all.push(two(f, x, y));
                    if level == 3 {
                        all.push(two(f, y, x));
                    }
                }
            }
        }
    }
    all.sort();
    all.dedup();
    all
}

/// A unit with a function for each of `cases`, all at the place `line`, and
/// where each function begins in it.
fn made_unit<'a>(line: &str, cases: impl Iterator<Item = &'a str>) -> (String, Vec<usize>) {
    let mut text = MADE.to_owned();
    let mut at = Vec::new();
    for (i, e) in cases.enumerate() {
        let _ = writeln!(text, "#line {line}");
        at.push(text.len());
        let _ = writeln!(text, "void f{i}() {{ v({e}); }}");
    }
    (text, at)
}

/// The functions of a unit that has errors, by index.
fn with_errors(path: &Path, at: &[usize]) -> Vec<usize> {
    let line = ["-fsyntax-only", "-std=c++20", "-ferror-limit=0", path.to_str().unwrap()];
    let report =
        run_front_end("kiln++", &line.map(str::to_owned), FrontEndOptions::default(), |_| ())
            .unwrap();
    let mut bad: Vec<usize> = report
        .diagnostics
        .iter()
        .filter(|d| d.level >= Level::Error)
        .map(|d| {
            let Physical::Known { loc, macro_chain } = &d.physical else {
                panic!("{d:?}");
            };
            let use_of = macro_chain.as_ref().and_then(MacroChain::outermost);
            let offset = use_of.map_or(loc.offset, |l| l.offset) as usize;
            at.partition_point(|&start| start <= offset) - 1
        })
        .collect();
    bad.sort_unstable();
    bad.dedup();
    bad
}

/// The tokens of each function of a unit, as the preprocessor writes them.
fn expanded(path: &Path) -> Vec<String> {
    let (out, err) = (SharedBuffer::default(), SharedBuffer::default());
    let io = Io {
        stdout: Box::new(SharedWriter::new(out.clone())),
        stderr: SharedWriter::new(err.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let line = ["-E", "-std=c++20", path.to_str().unwrap()].map(str::to_owned);
    assert_eq!(run_as("kiln++", &line, io), 0, "{}", err.contents());
    let text = out.contents();
    text.lines()
        .filter(|l| l.starts_with("void f"))
        .map(|l| l.split_once('{').unwrap().1.to_owned())
        .collect()
}

/// The rule that a token is `position` only as a function of one place,
/// over [`made_expressions`]. With every function at one place on both sides
/// no difference is one of position, and where the place alone changes, or
/// what is written, no function whose tokens changed is equal.
#[test]
fn a_made_token_is_a_position_only_when_the_place_alone_decides_it() {
    let dir = scratch::scratch("outcome-made");
    let path = |side: &str| dir.join(format!("{side}.cpp"));
    let unit = |side: &str, line: &str, cases: Vec<&str>| {
        let (text, at) = made_unit(line, cases.into_iter());
        std::fs::write(path(side), text).unwrap();
        at
    };
    let here = "100 \"unit.cpp\"";
    let mut cases = made_expressions();
    // Until both sides are without an error: one can hide another.
    loop {
        let before = unit("before", here, cases.iter().map(|c| &*c.0).collect());
        let after = unit("after", here, cases.iter().map(|c| &*c.1).collect());
        let bad = std::thread::scope(|s| {
            let other = s.spawn(|| with_errors(&path("after"), &after));
            let mut bad = with_errors(&path("before"), &before);
            bad.extend(other.join().unwrap());
            bad
        });
        if bad.is_empty() {
            break;
        }
        let mut keep = vec![true; cases.len()];
        for f in bad {
            keep[f] = false;
        }
        let mut keep = keep.into_iter();
        cases.retain(|_| keep.next().unwrap());
    }
    unit("moved", "2000 \"other_unit.cpp\"", cases.iter().map(|c| &*c.0).collect());
    let tokens = ["before", "after", "moved"].map(|side| expanded(&path(side)));
    assert!(tokens.iter().all(|t| t.len() == cases.len()));
    // What is wrong in one mode, and how many differences are of position.
    let mode = |table: bool| {
        let (mut wrong, mut positions) = (String::new(), 0);
        let args: &[&str] = if table { &[TABLE] } else { &[] };
        let side = |name: &str| side(&alone(&path(name), args), &Map::Identity).unwrap();
        let first = side("before");
        for (i, name) in [(1, "after"), (2, "moved")] {
            let second = side(name);
            let c = compare(&first.outcome, &second.outcome);
            for (row, verdict, _) in rows(&c, &first, &second, false) {
                let Some(f) = row.strip_prefix('f').and_then(|r| r.strip_suffix("()")) else {
                    continue;
                };
                let f: usize = f.parse().unwrap();
                let changed = tokens[0][f] != tokens[i][f];
                let position = verdict.contains("position");
                positions += usize::from(position);
                if (changed && verdict == "equal")
                    || (position && !(table && name == "moved"))
                    || verdict.starts_with("unknown")
                {
                    let _ = writeln!(wrong, "{name}, table {table}: {verdict} {:?}", cases[f]);
                }
            }
        }
        (wrong, positions)
    };
    let (plain, with_table) = std::thread::scope(|s| {
        let table = s.spawn(|| mode(true));
        (mode(false), table.join().unwrap())
    });
    let (wrong, positions) = (plain.0 + &with_table.0, with_table.1);
    assert!(wrong.is_empty(), "\n{wrong}");
    // The set is not empty of what it is about.
    assert!(cases.len() > 1000 && positions > 100, "{} {positions}", cases.len());
}

const COMMON: &str = "
struct A { int x; int y; A(int); ~A(); int m(); static int s; };
struct B { virtual int v(); };
struct D : B { int v() override; };
struct R { int *begin(); int *end(); };
enum E { e0, e1 = 4 };
void g(int); void g(long); int h(int); extern int n; extern long l; void *p();
template<int N> int t() { return N; }
";

/// The file `p` as an input, in C++20 unless `args` say otherwise.
fn alone(p: &Path, args: &[&str]) -> Input {
    let line = [&["-fsyntax-only", "-std=c++20"], args, &[p.to_str().unwrap()]].concat();
    Input { line: line.into_iter().map(str::to_owned).collect(), directory: None }
}

/// The verdict on the row of `f` in two units that share [`COMMON`].
fn verdicts(cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    row_verdicts("f", &[], cases)
}

/// The verdict on the row that `row` names, in units that share
/// [`COMMON`].
fn row_verdicts(row: &str, args: &[&str], cases: &[(&str, &str)]) -> Vec<RowVerdict> {
    let dir = scratch::scratch("outcome-pairs");
    let line = [&["-Wno-everything"], args].concat();
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{COMMON}{text}\n")).unwrap();
        side(&alone(&p, &line), &Map::Identity).unwrap()
    };
    cases
        .iter()
        .map(|(before, after)| {
            let (b, a) = (write("before.cpp", before), write("after.cpp", after));
            let c = compare(&b.outcome, &a.outcome);
            let is_row = |d: DeclId| is_named(&b.names[&d.index()], row);
            let found = c.rows.iter().find(|r| r.before.is_some_and(is_row));
            found.unwrap_or_else(|| panic!("no row of {row}: {:?}", b.names)).verdict
        })
        .collect()
}

fn all_are(cases: &[(&str, &str)], wanted: RowVerdict) {
    rows_are("f", &[], cases, wanted);
}

fn all_of(row: &str, cases: &[(&str, &str)], wanted: RowVerdict) {
    rows_are(row, &[], cases, wanted);
}

fn rows_are(row: &str, args: &[&str], cases: &[(&str, &str)], wanted: RowVerdict) {
    let mut wrong = String::new();
    for ((b, a), v) in cases.iter().zip(row_verdicts(row, args, cases)) {
        if v != wanted {
            let _ = writeln!(wrong, "{v:?}\n    {b}\n    {a}");
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// One fact of a function changes and its row is different.
#[test]
fn a_changed_fact_changes_the_row() {
    all_are(
        &[
            ("void f() { g(1); }", "void f() { g(2); }"),
            ("void f() { g(1); }", "void f() { g(1L); }"),
            ("void f() { g(n); }", "void f() { g(l); }"),
            ("void f() { ; }", "void f() { ; ; }"),
            ("void f() { { g(1); } g(2); }", "void f() { { g(1); g(2); } }"),
            ("int f(int a, int b) { return a; }", "int f(int a, int b) { return b; }"),
            ("int f(int a, int b) { return a - b; }", "int f(int a, int b) { return b - a; }"),
            ("int f(int a) { return a + 1; }", "int f(int a) { return a - 1; }"),
            ("int f(int a) { return ++a; }", "int f(int a) { return a++; }"),
            ("int f(int a) { return -a; }", "int f(int a) { return ~a; }"),
            ("bool f() { return true; }", "bool f() { return false; }"),
            ("int f(int a) { if (a) g(1); }", "int f(int a) { if (a) g(1); else g(1); }"),
            ("void f(int a) { if (a) g(1); g(2); }", "void f(int a) { if (a) { g(1); g(2); } }"),
            ("void f() { if constexpr (true) g(1); }", "void f() { if (true) g(1); }"),
            ("void f(int a) { while (a) g(1); }", "void f(int a) { do g(1); while (a); }"),
            ("void f(int a) { for (; a;) g(1); }", "void f(int a) { for (; a; --a) g(1); }"),
            ("void f(int a) { for (; a;) break; }", "void f(int a) { for (; a;) continue; }"),
            (
                "void f(int a) { switch (a) { case 1: g(1); } }",
                "void f(int a) { switch (a) { case 2: g(1); } }",
            ),
            (
                "void f(int a) { switch (a) { case 1: g(1); } }",
                "void f(int a) { switch (a) { default: g(1); } }",
            ),
            (
                "void f(int a) { switch (a) { case 1 ... 3: g(1); } }",
                "void f(int a) { switch (a) { case 1 ... 4: g(1); } }",
            ),
            ("void f() { a: g(1); b: g(2); goto a; }", "void f() { a: g(1); b: g(2); goto b; }"),
            ("void f(R &r) { for (int i : r) g(i); }", "void f(R &r) { for (long i : r) g(i); }"),
            (
                "void f() { try { g(1); } catch (int) {} }",
                "void f() { try { g(1); } catch (long) {} }",
            ),
            (
                "void f() { try { g(1); } catch (int) {} }",
                "void f() { try { g(1); } catch (...) {} }",
            ),
            ("void f() { throw 1; }", "void f() { throw; }"),
            ("void f() { asm(\"nop\"); }", "void f() { asm(\"hlt\"); }"),
            ("void f() { asm(\"nop\"); }", "void f() { asm volatile(\"nop\" : ); }"),
            (
                "void f(int a) { asm(\"\" : \"=r\"(a)); }",
                "void f(int a) { asm(\"\" : \"=m\"(a)); }",
            ),
            ("void f() { asm(\"\" : : : \"memory\"); }", "void f() { asm(\"\" : : : \"cc\"); }"),
            ("void f() { int a = 1; }", "void f() { long a = 1; }"),
            ("void f() { int a; }", "void f() { int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { static int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { const int a = 1; }"),
            ("void f() { int a = 1; }", "void f() { alignas(16) int a = 1; }"),
            ("void f() { alignas(8) int a = 1; }", "void f() { alignas(16) int a = 1; }"),
            ("void f() { A a(1); }", "void f() { A(1); }"),
            ("void f(A &a) { g(a.x); }", "void f(A &a) { g(a.y); }"),
            ("void f(A *a) { a->m(); }", "void f(A *a) { a->x; }"),
            ("int f(D &d) { return d.v(); }", "int f(D &d) { return d.D::v(); }"),
            ("int f(D &d) { return d.v(); }", "int f(D &d) { return d.B::v(); }"),
            ("int f() { return e0; }", "int f() { return e1; }"),
            ("int f() { return t<1>(); }", "int f() { return t<2>(); }"),
            ("void f(A *a) { delete a; }", "void f(A *a) { ::delete a; }"),
            ("void f(A *a) { delete a; }", "void f(A *a) { delete[] a; }"),
            (
                "unsigned long f() { return sizeof(int); }",
                "unsigned long f() { return sizeof(long); }",
            ),
            (
                "unsigned long f() { return sizeof(int); }",
                "unsigned long f() { return alignof(int); }",
            ),
            ("unsigned long f() { return sizeof n; }", "unsigned long f() { return sizeof l; }"),
            ("bool f() { return noexcept(h(1)); }", "bool f() { return noexcept(1); }"),
            (
                "bool f() { return __is_same(int, int); }",
                "bool f() { return __is_same(int, long); }",
            ),
            ("bool f() { return requires { h(1); }; }", "bool f() { return !requires { h(1); }; }"),
            ("int f(long a) { return (int)a; }", "int f(long a) { return (short)a; }"),
            ("void *f(int *a) { return a; }", "void *f(int *a) { return a + 1; }"),
            ("int f(int *a) { return a[1]; }", "int f(int *a) { return a[2]; }"),
            ("void f() { [[likely]] g(1); }", "void f() { [[unlikely]] g(1); }"),
            ("int f(int a) { return a ?: 1; }", "int f(int a) { return a ?: 2; }"),
        ],
        RowVerdict::Different,
    );
}

/// So does a specifier or an attribute of the function.
#[test]
fn a_changed_specifier_changes_the_row() {
    all_are(
        &[
            ("int f(int a) { return a; }", "int f(int a) noexcept { return a; }"),
            ("int f(int a) { return a; }", "[[noreturn]] int f(int a) { return a; }"),
            ("int f(int a) { return a; }", "__attribute__((noinline)) int f(int a) { return a; }"),
            (
                "__attribute__((aligned(16))) void f() {}",
                "__attribute__((aligned(32))) void f() {}",
            ),
            ("__attribute__((visibility(\"hidden\"))) void f() {}", "void f() {}"),
            ("void f() {}", "void f() asm(\"other\"); void f() {}"),
        ],
        RowVerdict::Different,
    );
}

/// So does the text of an attribute.
#[test]
fn a_changed_annotation_changes_the_row() {
    all_are(
        &[(
            "__attribute__((annotate(\"a\"))) void f() {}",
            "__attribute__((annotate(\"b\"))) void f() {}",
        )],
        RowVerdict::Different,
    );
}

/// How a function is emitted is in its row.
#[test]
fn a_changed_emission_changes_the_row() {
    let f = |s: &str| format!("{s} int f(int a) {{ return a; }} int g1() {{ return f(1); }}");
    let plain = f("");
    let texts = ["inline", "constexpr"].map(f);
    all_are(&texts.each_ref().map(|t| (plain.as_str(), t.as_str())), RowVerdict::Different);
}

/// One fact of a class changes and its row is different. Every class is
/// live by `f`.
#[test]
fn a_changed_fact_changes_the_class_row() {
    let live = |s: &str| format!("{s} int f(C &c) {{ return sizeof(c); }}");
    let cases = [
        ("struct C { int x; };", "struct C { long x; };"),
        ("struct C { int x; };", "struct C { int y; };"),
        ("struct C { int x, y; };", "struct C { int y, x; };"),
        ("struct C { int x; };", "class C { public: int x; };"),
        ("struct C { int x; };", "struct C { mutable int x; };"),
        ("struct C { int x : 3; };", "struct C { int x : 4; };"),
        ("struct C { int x : 3; };", "struct C { int x; };"),
        ("struct C { int : 3; int x; };", "struct C { int : 0; int x; };"),
        ("struct C { int x; };", "struct alignas(16) C { int x; };"),
        ("struct C { alignas(8) int x; };", "struct C { alignas(16) int x; };"),
        ("struct C { char a; int x; };", "struct __attribute__((packed)) C { char a; int x; };"),
        ("struct C { char a; int x; };", "#pragma pack(2)\nstruct C { char a; int x; };"),
        (
            "struct M {}; struct C { M m; int x; };",
            "struct M {}; struct C { [[no_unique_address]] M m; int x; };",
        ),
        ("struct C { int x; };", "struct C { int x = 1; };"),
        ("struct C { union { int x; long y; }; };", "struct C { union { int x; short y; }; };"),
        ("struct C { union { int x; long y; }; };", "struct C { struct { int x; long y; }; };"),
        ("struct C : B {};", "struct C : virtual B {};"),
        ("struct C : B {};", "struct C : private B {};"),
        ("struct M {}; struct C : B, M {};", "struct M {}; struct C : M, B {};"),
        ("struct C { ~C(); };", "struct C { virtual ~C(); };"),
        ("struct C { ~C(); };", "struct C { ~C() = default; };"),
        ("struct C { C(const C &); };", "struct C { C(const C &) = delete; };"),
        ("struct C { C(); };", "struct C { template<class T> C(T); C(); };"),
        ("struct C : B { int v(); };", "struct C : B { int v() final; };"),
        ("struct C : B { int v(); };", "struct C : B { int v(int); };"),
        // `C::v` overrides one function in both, and only which one differs.
        (
            "struct P { virtual int a(); virtual int v(); }; struct Q { virtual int b(); int v(); };
             struct C : P, Q { int v(); };",
            "struct P { virtual int a(); int v(); }; struct Q { virtual int b(); virtual int v(); };
             struct C : P, Q { int v(); };",
        ),
        ("struct C { virtual int w(); };", "struct C { virtual int w() = 0; };"),
        ("struct C { virtual int w(); int z(); };", "struct C { virtual int w(), z(); };"),
        ("struct C { int w(); };", "struct C { static int w(); };"),
        ("struct C { int x; };", "struct C final { int x; };"),
    ];
    let texts = cases.map(|(b, a)| (live(b), live(a)));
    let cases: Vec<_> = texts.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_of("C", &cases, RowVerdict::Different);
}

/// What sema completes on demand, and what says nothing about objects of
/// the class, is not in its row.
#[test]
fn a_use_of_a_class_does_not_change_its_row() {
    let live = |s: &str| format!("{s} int f(C &c) {{ return sizeof(c); }}");
    let cases = [
        ("struct C { int x; };", "struct C { int x; }; void g1(C c) { C d = c; d = c; }"),
        (
            "struct C { template<class T> void t(T) noexcept(sizeof(T) > 1); };",
            "struct C { template<class T> void t(T) noexcept(sizeof(T) > 1); };\
             bool b1 = noexcept(C().t(1));",
        ),
        (
            "template<class T> struct Q { void m() noexcept(T(1)); }; using C = Q<int>;",
            "template<class T> struct Q { void m() noexcept(T(1)); }; using C = Q<int>;\
             bool b1 = noexcept(C().m());",
        ),
        ("struct C { int x; };", "struct C { int x; typedef int T; friend void g(int); };"),
        ("struct C { int x; };", "struct C;\nstruct C { public: int x; };"),
    ];
    let texts = cases.map(|(b, a)| (live(b), live(a)));
    let cases: Vec<_> = texts.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    let (instance, plain): (Vec<_>, Vec<_>) =
        cases.into_iter().partition(|(b, _)| b.contains("struct Q"));
    all_of("C", &plain, RowVerdict::Equal);
    all_of("Q<int>", &instance, RowVerdict::Equal);
}

/// The same for an enumeration and a variable.
#[test]
fn a_changed_fact_changes_the_other_rows() {
    let cases = [
        ("enum F { k0, k1 };", "enum F { k0, k1 = 5 };"),
        ("enum F { k0, k1 };", "enum F { k0, k2 };"),
        ("enum F { k0, k1 };", "enum F : int { k0, k1 };"),
        ("enum F : int { k0, k1 };", "enum F : char { k0, k1 };"),
        ("enum F : int { k0, k1 };", "enum class F : int { k0, k1 };"),
        ("enum F : int;", "enum F : char;"),
    ];
    let texts =
        cases.map(|(b, a)| [b, a].map(|s| format!("{s} int f(F *e) {{ return e != nullptr; }}")));
    let cases: Vec<_> = texts.iter().map(|[b, a]| (b.as_str(), a.as_str())).collect();
    all_of("F", &cases, RowVerdict::Different);
    all_of(
        "v",
        &[
            ("int v = 1;", "int v = 2;"),
            ("int v = 1;", "long v = 1;"),
            ("int v = 1;", "int v;"),
            ("int v = 1;", "thread_local int v = 1;"),
            ("int v;", "thread_local int v;"),
            ("int v = 1;", "constinit int v = 1;"),
            ("int v = 1;", "alignas(16) int v = 1;"),
            ("int v = 1;", "__attribute__((section(\"s\"))) int v = 1;"),
            ("int v = 1;", "extern int v asm(\"w\"); int v = 1;"),
            ("int v = 1;", "__attribute__((weak)) int v = 1;"),
            ("int v = 1;", "__attribute__((visibility(\"hidden\"))) int v = 1;"),
            ("int v = h(1);", "int v = h(2);"),
            ("extern const int v; const int v = 1;", "extern const int v; const int v = 2;"),
            ("extern int v; int f() { return v; }", "extern long v; int f() { return v; }"),
            (
                "extern int v; int f() { return v; }",
                "extern thread_local int v; int f() { return v; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The same for a function without a definition and for a default member
/// initializer.
#[test]
fn a_changed_fact_changes_a_declared_row() {
    all_of(
        "u",
        &[
            ("int u(); int f() { return u(); }", "int u() noexcept; int f() { return u(); }"),
            ("int u(); int f() { return u(); }", "[[noreturn]] int u(); int f() { return u(); }"),
            (
                "int u(); int f() { return u(); }",
                "int u() __attribute__((pure)); int f() { return u(); }",
            ),
            ("int u(); int f() { return u(); }", "int u() asm(\"w\"); int f() { return u(); }"),
            ("int u(int); int f() { return u(1); }", "int u(int = 2); int f() { return u(1); }"),
        ],
        RowVerdict::Different,
    );
    all_of(
        "S::m",
        &[(
            "struct S { int m = 1; }; int f(S &s) { return s.m; }",
            "struct S { int m = 2; }; int f(S &s) { return s.m; }",
        )],
        RowVerdict::Different,
    );
}

/// The unit verdict on pairs of whole programs, in both orders, and what is
/// wrong with it.
fn unit_verdicts(args: &[&str], cases: &[(&str, &str)], wanted: UnitVerdict) -> String {
    check_units(args, cases, |c| c.unit == wanted)
}

fn check_units(
    args: &[&str],
    cases: &[(&str, &str)],
    accept: impl Fn(&Comparison) -> bool,
) -> String {
    let dir = scratch::scratch("outcome-units");
    let line = [&["-Wno-everything"], args].concat();
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{text}\n")).unwrap();
        side(&alone(&p, &line), &Map::Identity).unwrap()
    };
    let mut wrong = String::new();
    for (before, after) in cases {
        let (b, a) = (write("before.cpp", before), write("after.cpp", after));
        for (one, two, order) in [(&b, &a, ""), (&a, &b, " in the other order")] {
            let c = compare(&one.outcome, &two.outcome);
            if accept(&c) {
                continue;
            }
            let _ = writeln!(wrong, "{:?}{order}\n    {before}\n    {after}", c.unit);
            for (name, verdict, live) in rows(&c, one, two, false) {
                if live && verdict != "equal" {
                    let _ = writeln!(wrong, "        {verdict} {name}");
                }
            }
        }
    }
    wrong
}

fn units_are(cases: &[(&str, &str)], wanted: UnitVerdict) {
    let wrong = unit_verdicts(&[], cases, wanted);
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// A function without a definition that only an initializer names has a
/// live row: that it is weak is written at its declaration.
#[test]
fn a_function_that_only_an_initializer_names_is_live() {
    let pair = |rest: &str| {
        let unit = |weak: &str| {
            format!(
                "extern \"C\" void u();\n{weak}\nint r(void (*)()); using P = void (*)(); {rest}"
            )
        };
        (unit(""), unit("#pragma weak u"))
    };
    let known = [
        "int v = r(&u);",
        "struct S { static int v; }; int S::v = r(&u);",
        "struct S { static inline int v = r(&u); }; int f() { return S::v; }",
        "struct S { P p; S() : p(&u) {} }; S s;",
        "struct S { P p = &u; S() {} }; S s;",
        "template<P p> void t() { p(); } void f() { t<&u>(); }",
    ];
    // The stored value of the variable is or holds a pointer, which has no
    // rule yet: unknown, and equal is what it must not be.
    let open = [
        "P v = &u;",
        "P v[] = {&u};",
        "struct S { P p = &u; }; S s;",
        "struct S { static P v; }; P S::v = &u;",
        "constexpr P v = &u; void f() { v(); }",
        "constexpr P w() { return &u; } P v = w();",
        "void f() { static P v = &u; v(); }",
    ];
    for text in known.iter().chain(&open) {
        let (one, two) = pair(text);
        let equal = unit_verdicts(&[], &[(&one, &two)], UnitVerdict::Equal);
        let told = |l: &&str| l.starts_with("Different") || l.starts_with("Unknown");
        assert_eq!(equal.lines().filter(told).count(), 2, "{text}\n{equal}");
    }
    let known: Vec<_> = known.iter().map(|t| pair(t)).collect();
    let known: Vec<_> = known.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    units_are(&known, UnitVerdict::Different);
}

/// A candidate whose signature cannot be formed is no part of the unit's
/// code.
#[test]
fn a_dropped_candidate_does_not_change_the_unit() {
    let same = |s: &'static str| (s, s);
    let detect = "namespace d { template<class T> auto g(int) -> typename T::type;
                  template<class T> int g(...); } int f() { return sizeof(d::g<int>(0)); }";
    let call = "struct S { int x; }; int h(S, long) { return 1; }";
    let use_it = "int f(S s) { return h(s, 0); }";
    let never = "template<class T> typename T::type h(T, int);";
    units_are(
        &[
            same(detect),
            (&format!("{call} {use_it}"), &format!("{call} {never} {use_it}")),
            same("#include <vector>"),
            same("#include <string>"),
            same("#include <memory>"),
            same("#include <vector>\nint f() { return 0; }"),
        ],
        UnitVerdict::Equal,
    );
}

/// A member function leads to its class: to the layout behind `this`, and
/// in a constructor or destructor to the vtable.
#[test]
fn a_member_function_needs_its_class() {
    let returns = |text: &str| (text.to_owned(), text.replace("return 1", "return 2"));
    let wider = |text: &str| (text.to_owned(), text.replace("int a;", "long a;"));
    let cases = [
        returns("struct S { S(); virtual int v() { return 1; } }; S::S() {}"),
        returns("void g(); struct S { ~S(); virtual int v() { return 1; } }; S::~S() { g(); }"),
        returns("struct S { S(); virtual int v() { return 1; } }; S::S() = default;"),
        returns(
            "struct B { virtual int v() { return 0; } };
             struct S : B { S(); int v() override { return 1; } }; S::S() {}",
        ),
        returns(
            "template<class T> struct S { S(); virtual int v() { return 1; } };
             template<> S<int>::S() {}",
        ),
        wider("struct S { int a; void f(); }; void S::f() {}"),
        wider("struct S { int a; void f(); }; void g(S &s) { s.f(); }"),
        wider("struct S { int a; void f(); }; S *s(); void g() { s()->f(); }"),
        wider("struct S { int a; void f(); }; struct D : S {}; void g(D &d) { d.f(); }"),
        wider("struct S { int a; S(); S(int); }; void g() { S(1); }"),
        wider("struct S { int a; void f(); }; void h(void (S::*)()); void g() { h(&S::f); }"),
        wider(
            "struct S { int a; void f(); }; struct D : S {}; constexpr void (D::*p)() = &S::f;
             void g(D &d) { (d.*p)(); }",
        ),
        wider("struct S { int a; S(); }; S::S() {}"),
        wider("struct S { int a; operator int(); }; S::operator int() { return 1; }"),
        wider("struct Q { int a; }; struct S { Q q; void f(); }; void S::f() {}"),
        wider("struct S { struct { int a; }; void f(); }; void S::f() {}"),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    units_are(&cases, UnitVerdict::Different);
    // A static one has no object.
    let cases = [
        wider("struct S { int a; static int f(); }; int S::f() { return 1; }"),
        wider("struct S { int a; static int f(); }; int g() { return S::f(); }"),
        returns(
            "struct S { virtual int v() { return 1; } static int f(); }; int S::f() { return 3; }",
        ),
        returns(
            "inline int k() { return 1; } struct S { void f() { k(); } }; int g() { return 3; }",
        ),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    units_are(&cases, UnitVerdict::Equal);
}

/// What of a unit's order of declarations is in no row.
#[test]
fn the_order_of_declarations_does_not_change_the_rows() {
    let swap = |pre: &str, x: &str, y: &str, post: &str| {
        (format!("{pre} {x} {y} {post}"), format!("{pre} {y} {x} {post}"))
    };
    let cases = [
        swap(
            "struct G1 { int i; };",
            "struct D : G1 {};",
            "struct E : G1 {};",
            "int f(D d, E e) { return d.i + e.i; }",
        ),
        swap(
            "struct G1 { int i; }; struct G2 { int j; };",
            "struct D : G1, virtual G2 {};",
            "struct E : virtual G1, G2 {};",
            "int f(D &d, E &e) { return d.i + e.i + d.j + e.j; } G1 &g(E &e) { return e; }",
        ),
        swap("", "int a() { return 1; }", "int b() { return 2; }", ""),
        swap("", "void g() { extern int v; v = 1; }", "int v;", ""),
        swap("", "extern int v;", "int v = 1;", ""),
        swap("", "enum F { x };", "struct D { int i; };", "int f(D d) { return d.i + x; }"),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    equal_but_for_order(&cases);
    // A template is no event: its instantiation is made at the end.
    let template = swap(
        "template<class T> int t(T);",
        "int f() { return t(1); }",
        "template<class T> int t(T x) { return x; }",
        "",
    );
    units_equal(&[], &[(&template.0, &template.1)]);
    // The definition before the call gives g inferred nounwind.
    let block = swap("", "void g() { int k(); k(); }", "int k() { return 1; }", "");
    never_equal(&[], &[(&block.0, &block.1)]);
    // Here the order decides the linkage.
    let linkage =
        swap("", "extern const int v;", "const int v = 1;", "const int *f() { return &v; }");
    let wrong = unit_verdicts(&[], &[(&linkage.0, &linkage.1)], UnitVerdict::Equal);
    assert!(!wrong.is_empty());
    // Which base a cast goes to is in the row.
    let to = |path: &str| {
        format!(
            "struct G1 {{ int i; }}; struct G3 : G1 {{}}; struct G4 : G1 {{}}; struct G5 : G3, G4 {{}};
             int f(G5 &d) {{ return static_cast<{path} &>(d).i; }}"
        )
    };
    all_of("f", &[(&to("G3"), &to("G4"))], RowVerdict::Different);
}

/// The outcome of `text`, and `llvm.global_ctors` and `llvm.global_dtors`
/// of the module that code generation makes of it.
fn start_up(dir: &Path, name: &str, text: &str) -> (UnitOutcome, Vec<String>) {
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let p = dir.join(name);
    std::fs::write(&p, format!("{text}\n")).unwrap();
    let ir = Command::new(&kilnpp)
        .args(["-std=c++20", "-Wno-everything", "-S", "-emit-llvm", "-O0", "-o", "-"])
        .arg(&p)
        .output()
        .unwrap();
    assert!(ir.status.success(), "{text}");
    let ir = String::from_utf8(ir.stdout).unwrap();
    let lists = ir
        .lines()
        .filter(|l| l.starts_with("@llvm.global_ctors") || l.starts_with("@llvm.global_dtors"))
        .map(|l| l.replace(name, ""))
        .collect();
    (side(&alone(&p, &["-Wno-everything"]), &Map::Identity).unwrap().outcome, lists)
}

/// The functions that a `constructor` or `destructor` attribute runs are in
/// `init_order`, in the order code generation lists them.
#[test]
fn constructor_functions_are_in_the_order_of_initialization() {
    let dir = scratch::scratch("outcome-constructors");
    let run = |name: &str, text: &str| start_up(&dir, name, text);
    let c = "__attribute__((constructor))";
    let d = "__attribute__((destructor))";
    let first = format!("{c} void a() {{}}");
    let functions = [
        format!("inline void f() {{ struct L {{ {c} static void b() {{}} }}; }}"),
        format!("{c} void b() {{}}"),
        format!("{c} inline void b() {{}}"),
        format!("{c} static void b() {{}}"),
        format!("struct S {{ {c} static void b() {{}} }};"),
        format!("struct S {{ struct In {{ {c} static void b() {{}} }}; }};"),
        "__attribute__((constructor(200))) void b() {}".to_owned(),
        format!("{c} {d} void b() {{}}"),
        format!("template<class T> void t(T) {{}} template<> {c} void t(int) {{}}"),
        format!("extern \"C\" {{ {c} void b() {{}} }}"),
        format!("inline namespace n {{ {c} void b() {{}} }}"),
        format!("struct S {{ static void b(); }}; {c} void S::b() {{}}"),
        format!("struct S {{ {c} void b() {{}} }};"),
        format!("struct S {{ {c} friend void b(); }}; void b() {{}}"),
        format!(
            "template<class T> struct S; template<> struct S<int> {{ {c} static void b() {{}} }};"
        ),
    ];
    for f in &functions {
        let (one, in_one) = run("before.cpp", &format!("{first} {f}"));
        let (two, in_two) = run("after.cpp", &format!("{f} {first}"));
        assert_ne!(in_one, in_two, "{f}");
        let c = compare(&one, &two);
        assert_eq!(c.init_order, RowVerdict::Different, "{f}");
        assert!(only_order_differs(&c), "{f}\n{c:?}");
        assert_eq!(compare(&one, &one).unit, UnitVerdict::Equal, "{f}");
    }
    // One of each list: their places are not compared by the unit's code.
    // Another order is told all the same.
    let (one, in_one) = run("before.cpp", &format!("{first} {d} void b() {{}}"));
    let (two, in_two) = run("after.cpp", &format!("{d} void b() {{}} {first}"));
    assert_eq!(in_one, in_two);
    assert!(only_order_differs(&compare(&one, &two)));
    // Another priority, and an unordered variable whose place is fixed.
    let (one, in_one) = run("before.cpp", &first);
    let (two, in_two) = run("after.cpp", "__attribute__((constructor(200))) void a() {}");
    assert_ne!(in_one, in_two);
    assert_eq!(compare(&one, &two).init_order, RowVerdict::Different);
    let v = "int h(); inline int v = h();";
    let (one, in_one) = run("before.cpp", &format!("{first} {v}"));
    let (two, in_two) = run("after.cpp", &format!("{v} {first}"));
    assert_eq!(in_one, in_two);
    assert!(only_order_differs(&compare(&one, &two)));
    // Instantiations and friends are listed at first use.
    for text in [
        format!("template<class T> {c} void t(T) {{}} void f() {{ t(1); }}"),
        format!(
            "template<class T> struct S {{ {c} static void m() {{}} }};
             void f() {{ S<int>::m(); }}"
        ),
        format!("struct S {{ {c} friend void m(S *) {{}} }}; void f(S *s) {{ m(s); }}"),
    ] {
        let (one, _) = run("before.cpp", &text);
        let c = compare(&one, &one);
        assert!(matches!(c.init_order, RowVerdict::Unknown(_, _)), "{text}\n{c:?}");
        assert!(matches!(c.unit, UnitVerdict::Unknown(_)), "{text}\n{c:?}");
    }
}

/// The uses of two functions with a `constructor` or `destructor` attribute
/// change places. Of functions that are listed where they are defined that
/// changes nothing. A friend that a class defines and an instantiation are
/// listed where they are first used, which no row says: unknown.
#[test]
fn an_order_that_follows_the_uses_is_unknown() {
    let dir = scratch::scratch("outcome-uses");
    let run = |name: &str, text: &str| start_up(&dir, name, text);
    let uses = |unit: &str, one: &str, two: &str| {
        let text = |x: &str, y: &str| format!("{unit} {x} {y}");
        (text(one, two), text(two, one))
    };
    for a in ["constructor", "destructor", "constructor(200)"] {
        let c = format!("__attribute__(({a}))");
        let members = format!("{c} static void m() {{}} {c} static void n() {{}}");
        let by_definition = [
            uses(
                &format!("struct S {{ {members} }};"),
                "void f() { S::m(); }",
                "void k() { S::n(); }",
            ),
            uses(
                &format!(
                    "inline namespace i {{ {c} inline void m() {{}} {c} inline void n() {{}} }}"
                ),
                "void f() { m(); }",
                "void k() { n(); }",
            ),
        ];
        for (before, after) in &by_definition {
            let ((one, in_one), (two, in_two)) =
                (run("before.cpp", before), run("after.cpp", after));
            assert_eq!(in_one.len(), 1, "{before}");
            assert_eq!(in_one, in_two, "{before}");
            assert!(only_order_differs(&compare(&one, &two)), "{before}");
        }
        let by_use = [
            uses(
                &format!("struct T {{ {c} friend void m(T *) {{}} {c} friend void n(T *) {{}} }};"),
                "void f(T *t) { m(t); }",
                "void k(T *t) { n(t); }",
            ),
            uses(
                &format!(
                    "struct T {{ {c} friend void m(T *) {{}} }}; struct U {{ {c} friend void n(U *) {{}} }};"
                ),
                "void f(T *t) { m(t); }",
                "void k(U *t) { n(t); }",
            ),
            uses(
                &format!(
                    "template<class X> struct T {{ {c} friend void m(T *) {{}} {c} friend void n(T *) {{}} }};"
                ),
                "void f(T<int> *t) { m(t); }",
                "void k(T<int> *t) { n(t); }",
            ),
            uses(
                &format!("template<class X> struct S {{ {members} }};"),
                "void f() { S<int>::m(); }",
                "void k() { S<int>::n(); }",
            ),
            uses(
                &format!("template<int> {c} void t() {{}}"),
                "void f() { t<1>(); }",
                "void k() { t<2>(); }",
            ),
        ];
        for (before, after) in &by_use {
            let ((one, in_one), (two, in_two)) =
                (run("before.cpp", before), run("after.cpp", after));
            assert_ne!(in_one, in_two, "{before}");
            let c = compare(&one, &two);
            assert!(matches!(c.init_order, RowVerdict::Unknown(_, _)), "{before}\n{c:?}");
            assert!(matches!(c.unit, UnitVerdict::Unknown(_)), "{before}\n{c:?}");
        }
    }
}

/// Every function in the vtable of a live dynamic class is live.
#[test]
fn the_functions_of_a_live_vtable_are_live() {
    let dir = scratch::scratch("outcome-vtables");
    let p = dir.join("a.cpp");
    let text = "
        struct A { virtual int f(); virtual ~A(); virtual void g() {} int a; };
        struct B { virtual B *c() { return this; } virtual void p() = 0; int b; };
        struct V { virtual void v() {} virtual ~V() = default; int i; };
        struct D : A, virtual B, virtual V { int f() override; D *c() override; void p() override {} };
        struct E final : D { void v() override {} };
        struct M { M(); virtual void m() = delete; virtual void n(); };
        template<class T> struct Q : T { virtual void q() {} void g() override {} };
        struct Unused { virtual void u() {} };
        int D::f() { return 1; }
        D *D::c() { return this; }
        void use(D &d) { d.f(); }
        void make() { Q<A> q; E e; M m; }";
    std::fs::write(&p, text).unwrap();
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let line = [
            "-fsyntax-only".to_owned(),
            "-Wno-everything".to_owned(),
            format!("--target={target}"),
            p.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
            use kiln_ast::class::VTableComponent as C;
            let outcome = outcome_of(fe, &Map::Identity).unwrap();
            let ast = fe.ast;
            let rows = || outcome.rows.values().chain(&outcome.unkeyed);
            let reached: Vec<DeclId> = rows().filter(|r| r.live).map(|r| r.decl).collect();
            let mut met = Vec::new();
            for r in rows().filter(|r| r.live && r.kind == RowKind::Class) {
                let layout = match vtable_layout(ast, r.decl, &target_of(ast)) {
                    Ok(l) => l,
                    Err(VTableError::NotDynamic) => continue,
                    Err(e) => panic!("{e:?}"),
                };
                for c in layout.components {
                    let (C::Func(f) | C::CompleteDtor(f) | C::DeletingDtor(f) | C::UnusedFunc(f)) =
                        c
                    else {
                        continue;
                    };
                    let name = ast.decls.get(f).name();
                    assert!(reached.contains(&ast.first(f)), "{name:?} of {:?}", r.decl);
                    met.push(ast.first(f));
                }
            }
            met.sort_unstable();
            met.dedup();
            met.len()
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.unwrap() >= 15, "{:?}", report.value);
    }
}

/// An anonymous struct or union says itself how it is laid out.
#[test]
fn an_anonymous_class_writes_its_attributes() {
    let unit =
        |part: &str| format!("struct S {{ {part} }}; S h(); void g(S); void f() {{ g(h()); }}");
    let pair = |b: &str, a: &str| (unit(b), unit(a));
    let cases = [
        pair("struct { char c; int i; };", "struct __attribute__((packed)) { char c; int i; };"),
        pair("struct { char c; int i; };", "struct alignas(16) { char c; int i; };"),
        pair(
            "struct __attribute__((aligned(8))) { char c; int i; };",
            "struct __attribute__((aligned(16))) { char c; int i; };",
        ),
        pair(
            "char a; union { char c; int i; };",
            "char a; union __attribute__((packed)) { char c; int i; };",
        ),
        // Nested twice, and a union in a struct.
        pair(
            "struct { char a; struct { char c; int i; }; };",
            "struct { char a; struct __attribute__((packed)) { char c; int i; }; };",
        ),
        pair(
            "struct { char a; union { char c; int i; }; };",
            "struct { char a; union alignas(16) { char c; int i; }; };",
        ),
        // The attribute is of the one it is written on.
        pair(
            "struct alignas(16) { char c; }; struct { char d; };",
            "struct { char c; }; struct alignas(16) { char d; };",
        ),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    units_are(&cases, UnitVerdict::Different);
    let same = pair(
        "[[no_unique_address]] struct M {} m; struct { char c; int i; };",
        "[[no_unique_address]] struct M {} m; struct { char c; int i; };",
    );
    // A qualifier on an anonymous struct has no effect: the member has none.
    let qualified = pair("volatile struct { int i; };", "struct { int i; };");
    units_are(&[(&same.0, &same.1), (&qualified.0, &qualified.1)], UnitVerdict::Equal);
}

/// What a class row says of its members' exception specifications: nothing.
/// The function's own row does.
#[test]
fn an_exception_specification_is_in_the_row_of_its_function() {
    let class = "struct M { ~M(); }; struct S { virtual ~S(); M m; virtual int v(); int w(); };";
    let used = "int f(S &s) { return s.v() + s.w(); } void d(S &s) { s.~S(); }";
    let asked = "static_assert(noexcept(static_cast<S *>(nullptr)->~S()));";
    let special = |x: &str| {
        format!(
            "struct S {{ S(); S(const S &){x}; S &operator=(const S &){x}; int i; }}; S &f(S &s) {{ return s; }}"
        )
    };
    let virtual_ = |x: &str| {
        format!("struct S {{ virtual int v(){x}; int i; }}; int f(S &s) {{ return s.v(); }}")
    };
    let cases = [
        (format!("{class} {used}"), format!("{class} {asked} {used}")),
        (special(""), special(" noexcept")),
        (virtual_(""), virtual_(" noexcept")),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_of("S", &cases, RowVerdict::Equal);
    units_are(&[(&virtual_(""), &virtual_(" noexcept"))], UnitVerdict::Different);
}

/// Which of two bases is virtual is in the class row alone.
#[test]
fn a_class_row_says_which_base_is_virtual() {
    let bases = |b: &str| {
        format!(
            "struct G1 {{ int a; }}; struct G2 {{ int b; }}; struct S : {b} {{}};
             int f(S &s) {{ return s.a; }}"
        )
    };
    let (one, two) = (bases("virtual G1, G2"), bases("G1, virtual G2"));
    units_are(&[(&one, &two)], UnitVerdict::Different);
    all_of("S", &[(&one, &two)], RowVerdict::Different);
}

/// The key function and whether it has a body here are in the class row. The
/// vtable's emission says the same except in a module interface unit, which
/// emits every vtable of its classes.
#[test]
fn a_class_row_writes_its_key_function() {
    let class = "struct S { virtual int v(); virtual int w(); };";
    let define = "int S::v() { return 1; }";
    let used = "int f(S &s) { return s.v(); }";
    let unit = |open: &str, define: &str| format!("{open}{class} {define} {used}");
    let args = ["-x", "c++-module"];
    for (args, open) in [(&[][..], ""), (&args[..], "export module m; ")] {
        let (one, two) = (unit(open, ""), unit(open, define));
        let told = unit_verdicts(args, &[(&one, &two)], UnitVerdict::Equal);
        let row = |l: &str| l.trim() == "different S";
        assert_eq!(told.lines().filter(|l| row(l)).count(), 2, "{told}");
    }
}

/// Code generation knows the class of the C++ runtime that describes the
/// fundamental types by its name.
#[test]
fn a_class_that_code_generation_knows_by_name() {
    let unit = |ns: &str| {
        format!(
            "namespace {ns} {{ struct __fundamental_type_info {{ virtual ~__fundamental_type_info(); }};
             __fundamental_type_info::~__fundamental_type_info() {{}} }}"
        )
    };
    let dir = scratch::scratch("outcome-by-name");
    let line = ["-Wno-everything"];
    let verdict = |from: &str, to: &str| {
        let (p, q) = (dir.join("before.cpp"), dir.join("after.cpp"));
        std::fs::write(&p, unit(from)).unwrap();
        std::fs::write(&q, unit(to)).unwrap();
        let map = Map::Rename { from: from.to_owned(), to: to.to_owned() };
        compare(
            &side(&alone(&p, &line), &map).unwrap().outcome,
            &side(&alone(&q, &line), &Map::Identity).unwrap().outcome,
        )
        .unit
    };
    assert_eq!(verdict("old", "app"), UnitVerdict::Equal);
    assert_eq!(verdict("__cxxabiv1", "app"), UnitVerdict::Different);
    assert_eq!(verdict("old", "__cxxabiv1"), UnitVerdict::Different);
}

/// What the row of `x` says when it is not in the unit's code.
#[test]
fn a_row_is_live_when_the_unit_can_emit_it_or_refers_to_it() {
    let not_live = |s: &'static str| (s, s);
    all_of(
        "x",
        &[
            not_live("inline int x() { return 1; }"),
            not_live("inline int x() { return 1; } int f() { return sizeof(x()); }"),
            not_live("static_assert(sizeof(int)); inline int x = 1;"),
            not_live("struct x { int m(); };"),
            not_live("inline int x() { return 1; } void f() { if constexpr (false) x(); }"),
            not_live("inline int x() { return 1; } void f() { if constexpr (true); else x(); }"),
            not_live(
                "struct Q { int m() { return x(); } static inline int x() { return 1; } };\
                      inline int x() { return 1; } int f(Q &q) { return sizeof(q); }",
            ),
        ],
        RowVerdict::NotCompared,
    );
    let live = |s: &'static str| (s, s);
    all_of(
        "x",
        &[
            live("int x() { return 1; }"),
            live("__attribute__((used)) inline int x() { return 1; }"),
            live("inline int x() { return 1; } int f() { return x(); }"),
            live("inline int x() { return 1; } int n1 = x();"),
            live("int x;"),
            live("thread_local int x;"),
            live("struct Q { static int m; }; int x = 1, Q::m = x;"),
            live("inline int x() { return 1; } int f() { static int s = x(); return s; }"),
            live("inline int x() { return 1; } void f() { if constexpr (true) x(); else g(1); }"),
            live("inline int x() { return 1; } void f() { if (false) x(); }"),
            live(
                "inline int x() { return 1; } constexpr int c() { if consteval { return x(); }\
                  return 2; } int f() { return c(); }",
            ),
            live("inline int x = h(1);"),
            live("int o; extern int x __attribute__((alias(\"o\")));"),
            live("extern \"C\" int o() { return 1; } int x() __attribute__((alias(\"o\")));"),
            live("inline int x = 1; extern int o __attribute__((alias(\"x\")));"),
            live("inline int x = 1; int f() { return x; }"),
            live("struct x { int m; }; int f(x *(*p)[2]) { return 1; }"),
            live("struct x { int m; }; struct Q { x a[2]; }; Q q1;"),
            live("struct x { virtual int m(); }; int x::m() { return 1; }"),
            live(
                "inline int x() { return 1; } struct Q { virtual int m() { return x(); } };\
                  void f() { Q q; }",
            ),
            live(
                "inline int x() { return 1; } struct Q { ~Q() { x(); } }; struct P1 { Q q; };\
                  void f() { P1 p; }",
            ),
            live(
                "inline void x(void *) {} struct Q { virtual ~Q() {}\
                  void operator delete(void *p) { ::x(p); } }; void f() { Q q; }",
            ),
        ],
        RowVerdict::Equal,
    );
    // The attribute is one of x86.
    rows_are(
        "x",
        &["--target=x86_64-unknown-linux-gnu"],
        &[live("__attribute__((cpu_specific(generic))) void x() {}")],
        RowVerdict::Equal,
    );
}

/// The rows without a digest are counted, those that have no key too.
#[test]
fn the_live_rows_without_a_digest_are_counted() {
    let dir = scratch::scratch("outcome-live-unknown");
    let count = |text: &str| {
        let p = dir.join("unit.cpp");
        std::fs::write(&p, format!("{text}\n")).unwrap();
        let o = side(&alone(&p, &["-Wno-everything"]), &Map::Identity).unwrap().outcome;
        let unkeyed = o.unkeyed.iter().filter(|r| r.live).count();
        (o.live_unknown(), unkeyed)
    };
    // Internal names, pointers and the unnamed class declared with
    // `obj` have keys and values here.
    assert_eq!(count("int o; int g() { return o; }"), (0, 0));
    assert_eq!(count("int o; int *v = &o;"), (0, 0));
    assert_eq!(count("__attribute__((used)) static void s() {}"), (0, 0));
    assert_eq!(count("unsigned long f() { return sizeof([] { return 1; }); }"), (1, 0));
    let used = "struct { int a; } obj __attribute__((used));";
    assert_eq!(count(used), (0, 0));
    assert_eq!(
        count(&format!("{used} unsigned long f() {{ return sizeof([] {{ return 1; }}); }}")),
        (1, 0)
    );
    // An anonymous union still has no declarator to give it a key.
    let union = "static union { int u; long q; }; int get() { return u; }";
    assert_eq!(count(union), (2, 1));
    assert_eq!(count("int o; int *v = &o; static void s() {} void f() { s(); }"), (0, 0));
    assert_eq!(count("static void t() {}"), (0, 0));
}

/// A dispatcher has code and no body: it is in the outcome.
#[test]
fn a_dispatcher_is_live() {
    let dir = scratch::scratch("outcome-pairs");
    let outcome = |name: &str, cpus: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("__attribute__((cpu_dispatch({cpus}))) void f();\n")).unwrap();
        side(&alone(&p, &["--target=x86_64-unknown-linux-gnu"]), &Map::Identity).unwrap().outcome
    };
    let c = compare(&outcome("before.cpp", "generic"), &outcome("after.cpp", "atom, generic"));
    assert!(matches!(c.unit, UnitVerdict::Different | UnitVerdict::Unknown(_)), "{c:?}");
    assert!(c.rows.iter().any(|r| r.live), "{c:?}");
}

/// An allocation builtin writes the global function it calls.
#[test]
fn an_allocation_builtin_names_its_function() {
    let new = "void *f() { return __builtin_operator_new(4); }";
    let delete = "void f(void *p) { __builtin_operator_delete(p); }";
    let hidden = "__attribute__((noinline)) void operator delete(void *) noexcept;";
    all_are(&[(new, new), (delete, delete)], RowVerdict::Equal);
    all_of("operator delete", &[(delete, &format!("{hidden} {delete}"))], RowVerdict::Different);
}

/// Members of an anonymous union or struct are written by their place.
#[test]
fn members_of_anonymous_classes_have_a_place() {
    let two = "struct S { int a; union { int b; struct { int c, d; }; }; union { int e; }; };";
    let f = |body: &str| format!("{two} int f(S &s) {{ return {body}; }}");
    let texts = ["s.b", "s.c", "s.d", "s.e"].map(f);
    let same: Vec<_> = texts.iter().map(|t| (t.as_str(), t.as_str())).collect();
    all_are(&same, RowVerdict::Equal);
    let changed: Vec<_> = texts.windows(2).map(|w| (w[0].as_str(), w[1].as_str())).collect();
    all_are(&changed, RowVerdict::Different);
}

/// The declaration an `alignof` names.
#[test]
fn a_changed_declaration_changes_the_row() {
    all_are(
        &[(
            "unsigned long f() { return __alignof__(n); }",
            "unsigned long f() { return __alignof__(l); }",
        )],
        RowVerdict::Different,
    );
}

/// What does not change the typed tree does not change the row.
#[test]
fn spelling_does_not_change_the_row() {
    all_are(
        &[
            ("void f() { g(1); }", "\n\nvoid f()\n{\n  g(1);\n}"),
            ("void f() { g(1); }", "void f() { ::g((1)); }"),
            ("int f(int a) { return a; }", "int f(int); int f(int other) { return other; }"),
            ("int f(A &a) { return a.x; }", "int f(A &a) { return a.A::x; }"),
            ("int f(A &a) { return a.m(); }", "int f(A &a) { return a.A::m(); }"),
            ("bool f() { return noexcept(h(1)); }", "bool f() { return noexcept(h(2)); }"),
            (
                "__attribute__((noinline)) void f() {}",
                "__attribute__((noinline)) void f(); void f() {}",
            ),
            ("int f() { return 16; }", "int f() { return 0x10; }"),
            // The candidates that a call's lookup found beside the callee.
            (
                "namespace old { int o(unsigned char); int o(char); } int f(char x) { return old::o(x); }",
                "namespace old { int o(char); } int f(char x) { return old::o(x); }",
            ),
            (
                "namespace old { template<class T> int o(T *); int o(char); } int f(char x) { return old::o(x); }",
                "namespace old { int o(char); } int f(char x) { return old::o(x); }",
            ),
            ("int f() { return 16; }", "int f() { return 020; }"),
            // A designator that names the member whose turn it is.
            (
                "struct D2 { int a, b; }; int f() { D2 d = {1, 2}; return d.a; }",
                "struct D2 { int a, b; }; int f() { D2 d = {.a = 1, .b = 2}; return d.a; }",
            ),
            // The list that a nested designator opens has a flag of its own.
            (
                "struct D2 { int a, b; }; struct D3 { D2 d; }; int f() { D3 d = {1}; return d.d.a; }",
                "struct D2 { int a, b; }; struct D3 { D2 d; }; int f() { D3 d = {.d.a = 1}; return d.d.a; }",
            ),
            ("int f(int *p) { return *p; }", "typedef int U; int f(U *p) { return *p; }"),
            (
                "typedef int U; int f(U *p) { return *p; }",
                "typedef int U __attribute__((unused)); int f(U *p) { return *p; }",
            ),
        ],
        RowVerdict::Equal,
    );
}

/// What the walk cannot see is unknown.
#[test]
fn what_is_not_covered_is_unknown() {
    let same = |s: &'static str| (s, s);
    let cases = [
        same("void f(int a) { typedef int T[a]; }"),
        same("void f(int a) { int b[a]; }"),
        same("void f(int a, int b[a++]) {}"),
        same("unsigned long f(int a) { return sizeof(int[a]); }"),
        same("int f() __attribute__((alias(\"no_such_symbol\")));"),
        same("extern int f __attribute__((alias(\"no_such_symbol\")));"),
    ];
    for ((text, _), v) in cases.iter().zip(verdicts(&cases)) {
        assert!(
            match v {
                RowVerdict::Unknown(_, _) => true,
                RowVerdict::Equal
                | RowVerdict::EqualInCore(_)
                | RowVerdict::Different
                | RowVerdict::Added
                | RowVerdict::Removed
                | RowVerdict::LiveOnOneSide
                | RowVerdict::NotCompared => false,
            },
            "{v:?} {text}"
        );
    }
}

/// An absent weak target contributes its spelling to the reference's core.
#[test]
fn a_weakref_to_another_unit_compares_the_target_spelling() {
    for text in [
        r#"static int g1() __attribute__((weakref("o"))); int f() { return g1(); }"#,
        r#"static int g1 __attribute__((weakref("o"))); int f() { return g1; }"#,
    ] {
        all_of("g1", &[(text, text)], RowVerdict::Equal);
        let changed = text.replace(r#""o""#, r#""p""#);
        all_of("g1", &[(text, &changed)], RowVerdict::Different);
    }
}

/// A move can take away a symbol or supply it. Check both paths, even when
/// neither unit declares the target.
#[test]
fn a_weakref_spelling_on_either_side_of_the_move_is_unknown() {
    for symbol in ["_ZN6legacy1fEv", "_ZN4acme1fEv"] {
        let source = |ns: &str| {
            format!(
                r#"static int g1() __attribute__((weakref("{symbol}")));
                   namespace {ns} {{ int run() {{ return g1(); }} }}"#
            )
        };
        let wrong = inline_pair(
            &source("legacy"),
            &source("acme"),
            "move legacy -> acme\nunit unknown\nunknown SymbolNameString g1\n",
        );
        assert!(wrong.is_empty(), "{symbol}: {wrong}");
    }
}

/// Only the before side carries the move. Check the reason on the row
/// or unit item that writes the string, even without a live declaration.
#[test]
fn assembly_names_are_unknown_on_the_mapped_side() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    let rows = [
        "weak",
        "statement",
        "template-extern",
        "template-static",
        "identifier",
        "identifier-block",
        "identifier-c-var",
        "identifier-var",
    ];
    let items = [
        "file",
        "pragma",
        "pragma-unused",
        "block-alias",
        "identifier-alias",
        "identifier-weak",
        "identifier-weak-alias",
        "identifier-weak-unused",
    ];
    for name in rows.into_iter().chain(items) {
        let dir = root.join(format!("asm-name-{name}"));
        let e = expect_of(&dir);
        let (p, q) = inputs(&dir, &e);
        let before = side(&p, &e.map).unwrap();
        let after = side(&q, &Map::Identity).unwrap();
        let c = compare(&before.outcome, &after.outcome);
        let reason = UnknownReason::SymbolNameString;
        if rows.contains(&name) {
            let unknown = RowVerdict::Unknown(EditSide::Before, reason);
            assert!(c.rows.iter().any(|r| r.live && r.verdict == unknown), "{name}");
        } else {
            assert_eq!(c.unit, UnitVerdict::Unknown(Some((EditSide::Before, reason))), "{name}");
        }
        assert_eq!(after.outcome.unit.unknown(), None, "{name}");
    }
}

/// `cpu_dispatch` (x86 only) emits a resolver for a function without a body.
#[test]
fn a_dispatched_function_without_a_body_has_a_row() {
    let dir = scratch::scratch("outcome-dispatch");
    let args = ["--target=x86_64-unknown-linux-gnu"];
    let unit = |name: &str, cpus: &str| {
        let p = dir.join(name);
        let text = format!("__attribute__((cpu_dispatch({cpus}))) void f();\n");
        std::fs::write(&p, text).unwrap();
        side(&alone(&p, &args), &Map::Identity).unwrap().outcome
    };
    let one = unit("one.cpp", "generic, ivybridge");
    for (other, verdict) in
        [("generic, ivybridge", RowVerdict::Equal), ("generic, haswell", RowVerdict::Different)]
    {
        let c = compare(&one, &unit("other.cpp", other));
        assert_eq!(c.rows.iter().map(|r| r.verdict).collect::<Vec<_>>(), [verdict], "{other}");
    }
}

/// Code generation writes the place of an annotated field into each function
/// that accesses it; the row of the class has it.
#[test]
fn the_place_of_an_annotated_field_is_in_its_class_row() {
    let text = "struct S { int x __attribute__((annotate(\"a\"))); }; int f(S &s) { return s.x; }";
    let wrong = inline_pair(
        text,
        &format!("\n{text}"),
        "identity\nunit equal-in-core\nequal-in-core S position\nequal f",
    );
    assert!(wrong.is_empty(), "{wrong}");
}

/// The body of an instantiated generic lambda keeps a mark on what refers to
/// the function around it, which is no dependence.
#[test]
fn a_generic_lambda_that_uses_an_init_capture_has_a_row() {
    let unit = |capture: &str, body: &str| {
        format!("int g(int n) {{ return [{capture}](auto x) {{ return {body}; }}(1); }}")
    };
    for (capture, body) in [
        ("m = n", "m + x"),
        ("&m = n", "m + x"),
        ("m = n", "[&] { return m; }() + x"),
        ("n", "n + x"),
    ] {
        let before = unit(capture, body);
        for (after, verdict) in [(before.clone(), "equal"), (unit(capture, "x"), "different")] {
            let expect = format!("identity\nunit {verdict}\n{verdict} g");
            let wrong = inline_pair(&before, &after, &expect);
            assert!(wrong.is_empty(), "{wrong}");
        }
    }
}

/// A unit or a map that the comparison says nothing about, and why.
#[test]
fn unit_level_unknowns_have_their_reason() {
    let dir = scratch::scratch("outcome-unit");
    let text = "namespace old { void put(double); inline void f() { put(1); } }\n\
                namespace app { inline void put(double) {} }\n";
    let cpp = dir.join("a.cpp");
    std::fs::write(&cpp, text).unwrap();
    let rename = |from: &str, to: &str| Map::Rename { from: from.into(), to: to.into() };
    let reason = |p: &Path, args: &[&str], map: &Map| {
        let s = side(&alone(p, args), map).unwrap();
        let c = compare(&s.outcome, &s.outcome);
        match (s.outcome.unknown, c.unit) {
            (Some(r), UnitVerdict::Unknown(Some((_, q)))) if r == q && c.rows.is_empty() => {
                r.to_string()
            }
            other => panic!("{map:?} {other:?}"),
        }
    };
    assert_eq!(reason(&cpp, &[], &rename("old", "app")), "MapRejected(RenameCollision)");
    assert_eq!(reason(&cpp, &[], &rename("old", "std")), "ReservedNamespace");
    assert_eq!(reason(&cpp, &[], &rename("std::x", "app")), "ReservedNamespace");
    assert_eq!(reason(&cpp, &["-fsanitize=undefined"], &Map::Identity), "NodePlaces");
    let mapping = ["-fprofile-instr-generate", "-fcoverage-mapping"];
    assert_eq!(reason(&cpp, &mapping, &Map::Identity), "NodePlaces");
    // Neither a check that traps nor another sanitizer writes a place.
    for args in
        [&["-fsanitize=undefined", "-fsanitize-trap=undefined"][..], &["-fsanitize=address"]]
    {
        let s = side(&alone(&cpp, args), &Map::Identity).unwrap();
        assert_eq!(compare(&s.outcome, &s.outcome).unit, UnitVerdict::Equal, "{args:?}");
    }
    let c = dir.join("a.c");
    std::fs::write(&c, "int f(void) { return 1; }\n").unwrap();
    assert_eq!(reason(&c, &["-x", "c", "-std=c17"], &Map::Identity), "CMode");
    let (m, pcm, user) = (dir.join("m.cppm"), dir.join("m.pcm"), dir.join("user.cpp"));
    std::fs::write(&m, "export module m;\nexport int f() { return 41; }\n").unwrap();
    std::fs::write(&user, "import m;\nint g() { return f(); }\n").unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let built = Command::new(kilnpp)
        .args(["-std=c++20", "--precompile", "-o"])
        .args([&pcm, &m])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let import = format!("-fmodule-file=m={}", pcm.display());
    assert_eq!(reason(&user, &[&import], &Map::Identity), "UnitImportsModule");
}

/// What code generation reads from a type as it is written, and the
/// canonical type does not hold.
#[test]
fn a_fact_of_the_written_type_changes_the_row() {
    // The same function `f` over two meanings of the name `U`.
    let over = |plain: &str, other: &str, f: &str| (format!("{plain} {f}"), format!("{other} {f}"));
    let int = "typedef int U;";
    let wide = "typedef int U __attribute__((aligned(16)));";
    let narrow = "typedef int U __attribute__((aligned(1)));";
    let alias = "typedef int __attribute__((may_alias)) U;";
    let cases = [
        over(int, wide, "unsigned long f() { return alignof(U); }"),
        over(int, wide, "unsigned long f() { return alignof(const U); }"),
        over(int, narrow, "unsigned long f() { return alignof(U[2]); }"),
        over(int, narrow, "int f(const char *p) { return *(const U *)p; }"),
        over(int, wide, "void f() { U a; }"),
        over(int, wide, "void f() { U a = 1; g(a); }"),
        over(int, narrow, "void f() { U a[2]; }"),
        over(int, wide, "void f(U a) {}"),
        over(int, wide, "U f() { return 1; }"),
        over(int, narrow, "int f(U **p) { return **p; }"),
        over(int, narrow, "int f(U &p) { return p; }"),
        over(int, narrow, "typedef U V; int f(V *p) { return *p; }"),
        over(int, narrow, "using P = U *; int f(P p) { return *p; }"),
        over(int, narrow, "template <class T> using P = T *; int f(P<U> p) { return *p; }"),
        over(int, narrow, "bool f(U *p) { return __atomic_is_lock_free(sizeof(U), p); }"),
        over(int, alias, "int f(int *i, float *p) { *i = 1; *(U *)p = 0; return *i; }"),
        over(int, alias, "int f(U *p) { return *p; }"),
        over(int, alias, "void f(U (*p)[2]) { (*p)[0] = 1; }"),
        // On the first typedef-name, even where a class's own alignment is
        // the same.
        over(
            "typedef A U;",
            "typedef A U __attribute__((aligned(4)));",
            "void f(U *p) { p->m(); }",
        ),
        over(
            "typedef int *U __attribute__((align_value(32)));",
            "typedef int *U __attribute__((align_value(64)));",
            "int f(U p) { return *p; }",
        ),
        over(
            "typedef int *U;",
            "typedef int *U __attribute__((align_value(64)));",
            "int f(U p) { return *p; }",
        ),
    ];
    let cases: Vec<(&str, &str)> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_are(&cases, RowVerdict::Different);
    // The same facts, of another parameter.
    let call = |types: &str| {
        format!(
            "typedef __int128 W __attribute__((aligned(64)));
             void f(void (*p)(long, long, long, long, long, long, long, {types}), __int128 a) {{ p(1, 2, 3, 4, 5, 6, 7, a, 8, a); }}"
        )
    };
    all_are(&[(&call("W, long, __int128"), &call("__int128, long, W"))], RowVerdict::Different);
    // Before C++17 the canonical type does not say what a call through a
    // pointer can throw.
    let cases = [
        ("void f(void (*p)()) { p(); }", "void f(void (*p)() noexcept) { p(); }"),
        ("void f(void (*p)()) { p(); }", "void f(void (*p)() throw()) { p(); }"),
        (
            "void f(void (A::*p)(), A *a) { (a->*p)(); }",
            "void f(void (A::*p)() noexcept, A *a) { (a->*p)(); }",
        ),
        (
            "void k(); void f(decltype(&k) p) { p(); }",
            "void k() noexcept; void f(decltype(&k) p) { p(); }",
        ),
    ];
    rows_are("f", &["-std=c++14"], &cases, RowVerdict::Different);
}

/// How a specialization came to be decides its linkage.
#[test]
fn the_origin_of_a_specialization_changes_its_row() {
    let used = "template<class T> int f(T x) { return x; } int g() { return f(1); }";
    let member =
        "template<class T> struct S { int f() { return 1; } }; int g(S<int> &s) { return s.f(); }";
    let with = |base: &str, more: &str| format!("{base} {more}");
    let special = "template<class T> int f(T x) { return x; } template<> int f<int>(int x) { return x; } int g() { return f(1); }";
    rows_are(
        "f<int>",
        &[],
        &[
            (used, special),
            (used, &with(used, "template int f<int>(int);")),
            (special, &with(used, "template int f<int>(int);")),
            (
                "template<class T> inline int f(T x) { return x; } template<> inline int f<int>(int x) { return x; } int g() { return f(1); }",
                "template<class T> inline int f(T x) { return x; } int g() { return f(1); }",
            ),
        ],
        RowVerdict::Different,
    );
    // Nothing is emitted for either.
    let immediate = "template<class T> consteval int f(T x) { return x; } int g() { return f(1); }";
    rows_are(
        "f<int>",
        &[],
        &[(immediate, &with(immediate, "template int f<int>(int);"))],
        RowVerdict::Different,
    );
    let consteval = "template<class T> struct S { consteval int f() const { return 1; } };";
    let declared = "template<class T> struct S { __attribute__((visibility(\"default\"))) consteval int f() const; };";
    let defined = "template<class T> consteval int S<T>::f() const { return 1; }";
    let call = "int g() { S<int> s; return s.f(); }";
    rows_are(
        "S<int>::f",
        &[],
        &[
            (
                &format!("{consteval} {call}"),
                &format!(
                    "{consteval} template<> consteval int S<int>::f() const {{ return 1; }} {call}"
                ),
            ),
            (
                &format!("{consteval} {call}"),
                &format!("{consteval} {call} template struct S<int>;"),
            ),
            // The class covers the member, whose own kind stays implicit
            // and whose visibility is written.
            (
                &format!("{declared} {defined} {call}"),
                &format!("{declared} template struct S<int>; {defined} {call}"),
            ),
        ],
        RowVerdict::Different,
    );
    // Without a definition of its own the function has no row.
    rows_are(
        "f<int>",
        &[],
        &[(used, &with(used, "extern template int f<int>(int);"))],
        RowVerdict::Removed,
    );
    rows_are(
        "S<int>::f",
        &[],
        &[
            (member, &with(member, "template struct S<int>;")),
            (member, &with(member, "extern template struct S<int>;")),
            (member, &with(member, "template int S<int>::f();")),
        ],
        RowVerdict::Different,
    );
}

/// What `expect` says of two units, in both orders, without the literal table
/// and with it: what is wrong.
fn inline_pair(before: &str, after: &str, expect: &str) -> String {
    let dir = scratch::scratch("outcome-inline");
    std::fs::write(dir.join("before.cpp"), before).unwrap();
    std::fs::write(dir.join("after.cpp"), after).unwrap();
    let mut wrong = String::new();
    for table in [false, true] {
        let mut e = parse_expect(expect, table);
        e.args.push("-Wno-everything".to_owned());
        wrong += &pair(&dir, &e).unwrap();
    }
    if wrong.is_empty() { wrong } else { format!("{before}\n{after}\n{wrong}\n") }
}

fn check_asm_places(dir: &Path, expect: &str, kept: bool) {
    for target in TARGETS {
        for level in [19, 22] {
            for table in [false, true] {
                let mut e = parse_expect(expect, table);
                e.args.extend([target.to_owned(), format!("-fclang-compat={level}")]);
                assert_eq!(pair(dir, &e).unwrap(), "", "{} {:?}", dir.display(), e.args);
                let (p, q) = inputs(dir, &e);
                let (before, after) = (ir_of(&p).unwrap(), ir_of(&q).unwrap());
                for ir in [&before, &after] {
                    let call = ir.lines().find(|l| l.contains(" asm ")).unwrap();
                    // A callbr carries its metadata on its second line.
                    assert_eq!(ir.contains("!srcloc"), kept, "{ir}");
                    if !kept {
                        assert!(call.contains(r#"asm sideeffect """#), "{ir}");
                    }
                }
                if !kept {
                    assert_eq!(ir_difference(&before, &after, &e.map), "");
                }
            }
        }
    }
}

/// A moved macro invocation and a shift of the same invocation under identity.
/// The barrier itself is still in the IR and in the core.
#[test]
fn empty_asm_barrier_in_a_member() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome/asm-empty-barrier-move");
    let expect = std::fs::read_to_string(dir.join("expect")).unwrap();
    let before = std::fs::read_to_string(dir.join("before/main.cpp")).unwrap();
    let header = std::fs::read_to_string(dir.join("before/vend.h")).unwrap();
    let pad = scratch::scratch("asm-pad");
    write_pair(
        &pad,
        &[
            ("vend.h", &header),
            ("before.cpp", &before),
            ("after.cpp", &before.replace("void clear", "  void clear")),
        ],
    );
    check_asm_places(&dir, &expect, false);
    check_asm_places(&pad, "identity\nunit equal\nequal legacy::proj::Control::clear(int)", false);
}

#[test]
fn asm_statement_places_follow_the_emitted_metadata() {
    let dir = scratch::scratch("asm-places");
    for (stmt, kept) in [
        (r#"asm("")"#, false),
        (r#"asm volatile("" "" ::: "memory")"#, false),
        (r#"asm volatile("" ::: "memory", "memory")"#, false),
        (r#"SYNC("")"#, false),
        (r#"PASS(asm volatile("" ::: "memory"))"#, false),
        (r#"asm("nop")"#, true),
        (r#"asm(" ")"#, true),
        (r#"SYNC("nop")"#, true),
        (r#"PASS(asm volatile("nop" ::: "memory"))"#, true),
        (r#"asm("" : "=r"(x))"#, true),
        (r#"asm("" :: "r"(x))"#, true),
        (r#"asm("" ::: "cc")"#, true),
        (r#"asm("" ::: "memory", "cc")"#, true),
        (r#"asm goto("" :::: out); out: return 1"#, true),
    ] {
        let src = format!(
            "#define PASS(stmt) stmt\n\
             #define SYNC(s) asm volatile(s ::: \"memory\")\n\
             int f(int x) {{ {stmt}; return x; }}"
        );
        write_pair(&dir, &[("before.cpp", &src), ("after.cpp", &format!("  {src}"))]);
        let verdict = if kept {
            "unit equal-in-core\nequal-in-core f position"
        } else {
            "unit equal\nequal f"
        };
        check_asm_places(&dir, &format!("identity\n{verdict}"), kept);
    }
}

#[test]
fn an_empty_asm_statement_still_contributes_to_the_core() {
    let before = r#"void f() { asm volatile("" ::: "memory"); }"#;
    for after in [
        r#"void f() { asm volatile("" :::); }"#,
        r#"void f() { asm("" ::: "memory"); }"#,
        "void f() {}",
    ] {
        assert_eq!(inline_pair(before, after, "identity\nunit different\ndifferent f"), "");
    }
}

/// All declarations of a variable or function decide whether it has a row,
/// not the first alone.
#[test]
fn an_entity_first_declared_in_a_block_has_a_row() {
    let mut wrong = String::new();
    // A row is named by the first declaration of its entity.
    for (before, after, name) in [
        (
            "void g() { extern int v; }\nint v = 1;",
            "void g() { extern int v; }\nint v = 2;",
            "g()::v",
        ),
        (
            "extern \"C\" { void g() { extern int w; } }\nextern \"C\" int w = 1;",
            "extern \"C\" { void g() { extern int w; } }\nextern \"C\" int w = 2;",
            "g()::w",
        ),
        (
            "template<class T> void g() { extern int v; }\nint v = 1;",
            "template<class T> void g() { extern int v; }\nint v = 2;",
            "v",
        ),
    ] {
        let expect = |name: &str| {
            let g = name.rsplit_once("()::").map_or(String::new(), |(g, _)| format!("equal {g}\n"));
            format!("unit different\ndifferent {name}\n{g}")
        };
        wrong += &inline_pair(before, after, &expect(name));
        let inside = |text: &str| format!("namespace n {{\n{text}\n}}");
        wrong += &inline_pair(&inside(before), &inside(after), &expect(&format!("n::{name}")));
    }
    for (g, name) in [
        ("void g() { int k(); }", "g()::k"),
        ("template<class T> void g() { int k(); }", "k"),
        ("int k(); template<class T> void g() { int k(); }", "k"),
        ("struct S; template<class T> struct Q { void g() { int k(); } friend int k(); };", "k"),
    ] {
        wrong += &inline_pair(
            &format!("{g}\nint k() {{ return 1; }}"),
            &format!("{g}\nint k() {{ return 2; }}"),
            &format!("unit different\ndifferent {name}"),
        );
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    // In the block it names the entity, also when that was declared before.
    all_are(
        &[(
            "int v, w; int f() { extern int v; return v; }",
            "int v, w; int f() { extern int w; return w; }",
        )],
        RowVerdict::Different,
    );
}

/// A function that a class template defines as a friend is a pattern, with
/// all that is in it. Its instantiation has a row.
#[test]
fn a_friend_that_a_class_template_defines_is_a_pattern() {
    let mut wrong = String::new();
    for (before, after, expect) in [
        (
            "template <class T> struct A { friend int k() { return 1; } };\nint f() { return 1; }",
            "template <class T> struct A { friend int k() { return 9; } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend int k() { struct L { int m() { return 1; } int i = 1; }; enum E { e }; return L().m(); } };\nint f() { return 1; }",
            "template <class T> struct A { friend int k() { struct L { int m() { return 2; } int i = 2; }; enum E { e, d }; return L().m(); } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend bool eq(const A &a, const A &b) { return &a == &b; } };\nint f() { return 1; }",
            "template <class T> struct A { friend bool eq(const A &a, const A &b) { return &b == &a; } };\nint f() { return 1; }",
            "unit equal\nequal f",
        ),
        (
            "template <class T> struct A { friend int k(A) { return 1; } };\nint f() { return k(A<int>()); }",
            "template <class T> struct A { friend int k(A) { return 9; } };\nint f() { return k(A<int>()); }",
            "unit different\ndifferent k\nequal f",
        ),
        (
            "int k(); template <class T> struct A { friend int k() { return 1; } };\nA<int> a; int f() { return k(); }",
            "int k(); template <class T> struct A { friend int k() { return 9; } };\nA<int> a; int f() { return k(); }",
            "unit different\ndifferent k\nequal f",
        ),
    ] {
        wrong += &inline_pair(before, after, expect);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// What sema adds to a constructor or destructor, and how a definition is
/// emitted: facts of the function that its body does not show.
#[test]
fn a_fact_beside_the_body_changes_the_row() {
    let different = |row: &str, cases: &[(&str, &str)]| {
        rows_are(row, &[], cases, RowVerdict::Different);
    };
    different(
        "V::V",
        &[
            (
                "struct V { int a; V(); }; V::V() : a(1) {}",
                "struct V { int a; V(); }; V::V() : a(2) {}",
            ),
            ("struct V { int a; V(); }; V::V() : a(1) {}", "struct V { int a; V(); }; V::V() {}"),
            (
                "struct V { int a, b; V(); }; V::V() : a(1) {}",
                "struct V { int a, b; V(); }; V::V() : b(1) {}",
            ),
            ("struct V : A { V(); }; V::V() : A(1) {}", "struct V : A { V(); }; V::V() : A(2) {}"),
        ],
    );
    // The deallocation function that the deleting destructor calls.
    different(
        "V::~V",
        &[(
            "struct V { virtual ~V(); void operator delete(void *); }; V::~V() {}",
            "struct V { virtual ~V(); void operator delete(void *, unsigned long); }; V::~V() {}",
        )],
    );
    // With its key function defined here a class's table is emitted, and its
    // virtual functions with it. The call makes the function live in both.
    different(
        "V::f",
        &[(
            "struct V { virtual void f(); }; inline void V::f() {} void u(V &v) { v.V::f(); }",
            "struct V { virtual void o(); virtual void f(); }; inline void V::f() {} void u(V &v) { v.V::f(); }",
        )],
    );
    // What the deallocation function is given: the conversion of `this`.
    let destroying = |v: &str| {
        format!(
            "namespace std {{ struct destroying_delete_t {{}}; }}
             struct Q {{ void operator delete(Q *, std::destroying_delete_t); }};
             struct M : Q {{}}; struct V : {v} {{ virtual ~V(); }}; V::~V() {{}}"
        )
    };
    different("V::~V", &[(&destroying("Q"), &destroying("M"))]);
    // The constructor that an inherited one stands for, where the base's
    // own is an inherited one too. It has that constructor's name.
    let inherits = |from: &str| {
        format!(
            "struct A1 {{ A1(); A1(int); }}; struct A2 {{ A2(); A2(int); }};
             struct V0 : A1, A2 {{ using {from}; }}; struct V : V0 {{ using V0::V0; }}; V v(1);"
        )
    };
    different("V::A1", &[(&inherits("A1::A1"), &inherits("A2::A2"))]);
    // An explicit object parameter is in the function's key.
    let (object, none) = (
        "struct V { int f(this V v) { return 1; } };",
        "struct V { static int f(V v) { return 1; } };",
    );
    rows_are("V::f", &["-std=c++23"], &[(object, none), (none, object)], RowVerdict::Removed);
}

/// What `expect` says of two units for both targets.
fn cast_pair(before: &str, after: &str, expect: &str) -> String {
    ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]
        .map(|target| inline_pair(before, after, &format!("args --target={target}\n{expect}\n")))
        .concat()
}

/// One line of `expect` for each of `rows`, under the name `name` gives it.
fn equal_rows(rows: &[&str], name: impl Fn(&str) -> String) -> String {
    rows.iter().fold(String::new(), |lines, r| lines + "\nequal " + &name(r))
}

/// Classes with bases, which come first in the unit or last: the place of
/// every other base among the bases of the unit changes, and nothing else.
const OTHER_BASES: [&str; 2] = [
    "struct X {}; struct Y : X {};",
    "struct X {}; template<class T> struct Y : X {}; static_assert(sizeof(Y<int>) == 1);",
];

/// A cast's path is written as its bases, not as their numbers in the unit
/// (reduced from real code: a member function of a class template that calls
/// a member of its base).
#[test]
fn a_base_path_does_not_hold_the_place_of_its_bases() {
    let mut wrong = String::new();
    let a = "struct A { int i; int a() const { return 1; } };";
    for (text, rows) in [
        (
            "struct B : A { int f() const { return this->a(); } };
             int use(const B &b) { return b.f(); }",
            &["B::f", "use"][..],
        ),
        (
            "template<class T> struct B : A { int f() const { return this->a(); } };
             int use(const B<int> &b) { return b.f(); }",
            &["B<int>::f", "use"],
        ),
        (
            "struct M : A {}; struct B : M { int f() const { return this->a(); } };
             int use(const B &b) { return b.f(); }",
            &["B::f", "use"],
        ),
        (
            "struct B : virtual A { int f() { return i; } }; int use(B &b) { return b.f(); }",
            &["B::f", "use"],
        ),
        (
            "struct M : virtual A {}; struct B : M { int f() { return i; } };
             int use(B &b) { return b.f(); }",
            &["B::f", "use"],
        ),
        (
            "struct M : A {}; struct B : M {};
             B *p(A *a) { return static_cast<B *>(a); }
             B &r(A &a) { return static_cast<B &>(a); }",
            &["p", "r"],
        ),
        (
            "struct M : A {}; struct B : M {}; using F = int (A::*)() const; using G = int (B::*)() const;
             G up(F f) { return f; } F down(G g) { return static_cast<F>(g); }",
            &["up", "down"],
        ),
    ] {
        for others in OTHER_BASES {
            let (last, first) =
                (format!("{a}\n{text}\n{others}"), format!("{others}\n{a}\n{text}"));
            let equal = equal_rows(rows, str::to_owned);
            wrong += &cast_pair(&last, &first, &format!("unit unknown{equal}"));
            // The same edit, and the namespace has another name or its
            // declarations move to another one.
            let moved = |ns: &str, text: &str| format!("namespace {ns} {{\n{a}\n{text}\n}}");
            let (before, after) = (
                format!("{}\n{others}", moved("legacy", text)),
                format!("{others}\n{}", moved("acme", text)),
            );
            let equal = equal_rows(rows, |r| format!("legacy::{r}"));
            for map in ["rename legacy -> acme", "move legacy -> acme"] {
                let expect = format!("{map}\nunit unknown{equal}");
                wrong += &cast_pair(&before, &after, &expect);
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Another base on the path, or a step that becomes virtual or stops being
/// it: the type of the cast and what is called stay the same.
#[test]
fn a_changed_base_path_changes_the_row() {
    let mut wrong = String::new();
    // The base of `N1` and that of `B`.
    let unit = |ns: &str, [n1, b]: [&str; 2], text: &str| {
        format!(
            "namespace {ns} {{ struct A {{ int i; int a() const {{ return 1; }} }};
             struct M {{ int m; }}; struct N1 : {n1} {{}}; struct N2 : M, A {{}};
             {} }}",
            text.replace("BASE", b)
        )
    };
    let mut changed = |row: &str, text: &str, one: [&str; 2], two: [&str; 2]| {
        // The classes whose bases change, and those that only one side uses.
        let classes = match (one, two) {
            ([_, "N1"], [_, "N2"]) => {
                "different old::B\nlive-on-one-side old::M\n\
                 live-on-one-side old::N1\nlive-on-one-side old::N2"
            }
            ([n1, _], [n2, _]) if n1 != n2 => "different old::B\ndifferent old::N1",
            _ => "different old::B",
        };
        for map in ["identity", "rename old -> app"] {
            let to = if map == "identity" { "old" } else { "app" };
            let expect = format!("{map}\nunit different\ndifferent old::{row}\n{classes}");
            for (b, a) in [(one, two), (two, one)] {
                wrong += &cast_pair(&unit("old", b, text), &unit(to, a, text), &expect);
            }
        }
    };
    for (row, text) in [
        (
            "B::f",
            "struct B : BASE { int f() const { return this->a(); } };
             int use(const B &b) { return b.f(); }",
        ),
        ("f", "struct B : BASE {}; A *f(B *b) { return b; }"),
        ("f", "struct B : BASE {}; A &f(B &b) { return static_cast<A &>(b); }"),
    ] {
        changed(row, text, ["A", "N1"], ["A", "N2"]);
        changed(row, text, ["A", "A"], ["A", "virtual A"]);
        // One virtual step of two, the first and the second, and which.
        changed(row, text, ["A", "N1"], ["A", "virtual N1"]);
        changed(row, text, ["A", "N1"], ["virtual A", "N1"]);
        changed(row, text, ["virtual A", "N1"], ["A", "virtual N1"]);
    }
    // A cast to a derived class or of a member pointer has no virtual step
    // ([expr.static.cast], [conv.mem]).
    for text in [
        "struct B : BASE {}; B *f(A *a) { return static_cast<B *>(a); }",
        "struct B : BASE {}; B &f(A &a) { return static_cast<B &>(a); }",
        "struct B : BASE {}; using F = int (A::*)() const; using G = int (B::*)() const;
         G f(F f) { return f; }",
        "struct B : BASE {}; using F = int (A::*)() const; using G = int (B::*)() const;
         F f(G g) { return static_cast<F>(g); }",
    ] {
        changed("f", text, ["A", "N1"], ["A", "N2"]);
    }
    // The base and what is called change together.
    let of = |base: &str| {
        format!(
            "struct A {{ int a() const {{ return 1; }} }}; struct A2 {{ int a() const {{ return 1; }} }};
             struct B : {base} {{ int f() const {{ return this->a(); }} }};
             int use(const B &b) {{ return b.f(); }}"
        )
    };
    let expect = "unit different\ndifferent B::f\ndifferent B
        live-on-one-side A\nlive-on-one-side A2
        live-on-one-side A::a\nlive-on-one-side A2::a";
    wrong += &cast_pair(&of("A"), &of("A2"), expect);
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The strings of an `availability` attribute are written as their text, not
/// as their numbers in the unit's table of names.
#[test]
fn an_availability_attribute_is_written_by_its_text() {
    let f =
        |args: &str| format!("__attribute__((availability({args}))) int f(int a) {{ return a; }}");
    let all = "macos, strict, introduced=10.4, deprecated=10.6, obsoleted=10.7.1, \
               replacement=\"g\", message=\"use g\"";
    let mut wrong = String::new();
    for args in [all, "macos, unavailable, message=\"use g\"", "macos, introduced=10.4"] {
        // Other names come first in one of the units.
        let before = format!("{}\nextern int other, names, of, the_unit;", f(args));
        let after = format!("extern int other, names, of, the_unit;\n{}", f(args));
        wrong += &cast_pair(&before, &after, "unit unknown\nequal f");
    }
    for (from, to) in [
        ("macos", "ios"),
        ("strict, ", ""),
        ("introduced=10.4", "introduced=10.5"),
        ("introduced=10.4", "introduced=10"),
        ("deprecated=10.6", "deprecated=11.6"),
        ("obsoleted=10.7.1", "obsoleted=10.7.2"),
        ("obsoleted=10.7.1", "obsoleted=10.7"),
        ("use g", "use h"),
        ("replacement=\"g\"", "replacement=\"h\""),
        (", message=\"use g\"", ""),
        ("replacement=\"g\", ", ""),
        ("introduced=10.4", "unavailable"),
    ] {
        let after = f(&all.replace(from, to));
        assert_ne!(after, f(all));
        wrong += &cast_pair(&f(all), &after, "unit different\ndifferent f");
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The unavailable flag changes on its own. Replacing an introduced version
/// at the same time would hide an omitted flag.
#[test]
fn unavailable_alone_changes_the_function() {
    let wrong = cast_pair(
        r#"__attribute__((availability(macos, message="use g"))) int f(int a) { return a; }"#,
        r#"__attribute__((availability(macos, unavailable, message="use g"))) int f(int a) { return a; }"#,
        "unit different\ndifferent f",
    );
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The settings and the format of an outcome are compared before its rows.
#[test]
fn outcomes_of_other_settings_are_not_compared() {
    let dir = scratch::scratch("outcome-config");
    let p = dir.join("a.cpp");
    std::fs::write(&p, "int f() { return 1; }\n").unwrap();
    let outcome = |args: &[&str]| side(&alone(&p, args), &Map::Identity).unwrap().outcome;
    let (plain, table) = (outcome(&[]), outcome(&["-fkiln-builtin-literals"]));
    let is_unknown = |b: &UnitOutcome, a: &UnitOutcome| {
        let c = compare(b, a);
        assert!(c.rows.is_empty());
        assert_eq!(c.unit, UnitVerdict::Unknown(None));
    };
    assert_eq!(compare(&plain, &outcome(&[])).unit, UnitVerdict::Equal);
    is_unknown(&plain, &table);
    is_unknown(&table, &plain);
    let mut other = plain.clone();
    other.scheme = "another";
    is_unknown(&plain, &other);
    is_unknown(&other, &plain);
}

/// The items of a unit that have no entity are compared beside its rows.
#[test]
fn items_without_an_entity_decide_the_unit() {
    let dir = scratch::scratch("outcome-items");
    let outcome = |name: &str, item: &str| {
        let p = dir.join(name);
        std::fs::write(&p, format!("{item}\nint f() {{ return 1; }}\n")).unwrap();
        side(&alone(&p, &[]), &Map::Identity).unwrap().outcome
    };
    let mut wrong = String::new();
    for (item, other) in [
        ("asm(\"nop\");", "asm(\"int3\");"),
        ("#pragma comment(lib, \"m\")", "#pragma comment(lib, \"n\")"),
    ] {
        for (after, unit) in [
            (item, UnitVerdict::Equal),
            (other, UnitVerdict::Different),
            ("", UnitVerdict::Different),
        ] {
            let c = compare(&outcome("before.cpp", item), &outcome("after.cpp", after));
            if c.unit != unit || c.rows.iter().any(|r| r.verdict != RowVerdict::Equal) {
                let _ = writeln!(wrong, "{item} {after} {c:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Two definitions with one key: the versions of a multiversioned function.
#[test]
fn two_entities_with_one_key_are_unknown() {
    let of = |avx2: &str| {
        format!(
            "__attribute__((target(\"default\"))) int f() {{ return 1; }}
             __attribute__((target(\"avx2\"))) int f() {{ return {avx2}; }}"
        )
    };
    let args = &["--target=x86_64-unknown-linux-gnu"];
    let unknown = RowVerdict::Unknown(EditSide::Before, UnknownReason::DuplicateKey);
    rows_are("f", args, &[(&of("2"), &of("2")), (&of("2"), &of("3"))], unknown);
}

/// A template's definition has no row, however it was declared before.
#[test]
fn a_pattern_has_no_row() {
    let text = "template<class T> int f(T); template<class T> int f(T x) { return x; }
        template<class T> struct S; template<class T> struct S {
            int m(); static int s; struct N; enum E : int; template<class U> int t(U);
            int d = 1; S(); friend int r(S) { return 1; }
        };
        template<class T> int S<T>::m() { return 1; }
        template<class T> S<T>::S() : d(2) {}
        template<class T> int S<T>::s = 1;
        template<class T> struct S<T>::N { int i = 1; void n() {} };
        template<class T> enum S<T>::E : int { e };
        template<class T> template<class U> int S<T>::t(U) { return 1; }
        template<class T> struct S<T *> { int i = 1; void p() {} };
        template<class T> extern const int v; template<class T> const int v = 1;
        template<class T> const int v<T *> = 2;
        struct O { template<class T> void o() { struct L { int i = 1; void l() {} }; } };
        void a() { auto g = [](auto x) { struct L { void l() {} }; return x; }; }";
    let dir = scratch::scratch("outcome-patterns");
    let p = dir.join("a.cpp");
    std::fs::write(&p, text).unwrap();
    let s = side(&alone(&p, &[]), &Map::Identity).unwrap();
    let mut found: Vec<&str> = s.names.values().map(String::as_str).collect();
    found.sort_unstable();
    // The complete generic closure belongs to the enclosing function.
    assert_eq!(found, ["O", "a()"]);
}

/// The class facts of a local class: its tag, its definition bits, the
/// `#pragma pack` it was defined under, its attributes. The class is not
/// used, so nothing else in the row can tell the two apart.
#[test]
fn a_local_class_writes_its_own_facts() {
    all_are(
        &[
            (
                "void f() { struct C { public: int a; }; }",
                "void f() { class C { public: int a; }; }",
            ),
            ("void f() { struct C { int a; int b; }; }", "void f() { union C { int a; int b; }; }"),
            ("void f() { struct C { int a; }; }", "void f() { struct C final { int a; }; }"),
            (
                "void f() {\n#pragma pack(1)\nstruct C { char a; int b; };\n#pragma pack()\n}",
                "void f() {\n#pragma pack(2)\nstruct C { char a; int b; };\n#pragma pack()\n}",
            ),
            (
                "void f() { struct C { char a; int b; }; }",
                "void f() { struct __attribute__((packed)) C { char a; int b; }; }",
            ),
            (
                "void f() { struct alignas(8) C { int a; }; }",
                "void f() { struct alignas(16) C { int a; }; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// How many bases, which, and for each `virtual` and the access.
#[test]
fn a_local_class_writes_its_bases() {
    const B: &str = "struct P { int p; }; struct Q { int p; };";
    let pair = |before: &str, after: &str| {
        let one = |bases: &str| format!("{B} void f() {{ struct C {bases} {{ int a; }}; }}");
        (one(before), one(after))
    };
    let cases = [
        pair(": P", ": Q"),
        pair(": P, Q", ": Q, P"),
        pair(": virtual P, virtual Q", ": virtual P, Q"),
        pair(": private P", ": protected P"),
    ];
    let cases: Vec<_> = cases.iter().map(|(b, a)| (b.as_str(), a.as_str())).collect();
    all_are(&cases, RowVerdict::Different);
}

/// What a member function's declaration says beside its type.
#[test]
fn a_member_of_a_local_class_writes_its_specifiers() {
    all_are(
        &[
            (
                "void f() { struct C { int g() { return 1; } }; }",
                "void f() { struct C { constexpr int g() { return 1; } }; }",
            ),
            (
                "void f() { struct C { C(int) {} }; }",
                "void f() { struct C { explicit C(int) {} }; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The deallocation function of a virtual destructor: a using-declaration
/// chooses it, and writes nothing itself.
#[test]
fn a_virtual_destructor_of_a_local_class_writes_its_deallocation_function() {
    const B: &str = "struct P { void operator delete(void *); };
                     struct Q { void operator delete(void *); };";
    let one = |from: &str| {
        format!(
            "{B} void f() {{ struct C : P, Q {{ using {from}::operator delete; \
             virtual ~C() {{}} }}; }}"
        )
    };
    all_are(&[(&one("P"), &one("Q"))], RowVerdict::Different);
}

/// `mutable` and the width of a bit-field.
#[test]
fn a_field_of_a_local_class_writes_its_flags_and_width() {
    all_are(
        &[
            (
                "void f() { struct C { mutable int a; int b; }; }",
                "void f() { struct C { int a; mutable int b; }; }",
            ),
            (
                "int f(int v) { struct C { int a : 3; }; C c; c.a = v; return c.a; }",
                "int f(int v) { struct C { int a : 4; }; C c; c.a = v; return c.a; }",
            ),
        ],
        RowVerdict::Different,
    );
}

/// The underlying type, the promotion type, whether the first is fixed,
/// whether the enumeration is scoped. The enumerations are empty: a value
/// would have the type too. A `mode` replaces the underlying type and leaves
/// the promotion type of the written one.
#[test]
fn a_local_enumeration_writes_its_types_and_flags() {
    all_are(
        &[
            ("void f() { enum E : short {}; }", "void f() { enum E : signed char {}; }"),
            (
                "void f() { enum __attribute__((mode(HI))) E : int {}; }",
                "void f() { enum __attribute__((mode(HI))) E : long {}; }",
            ),
            ("void f() { enum E {}; }", "void f() { enum E : unsigned {}; }"),
            ("void f() { enum E : int {}; }", "void f() { enum class E : int {}; }"),
        ],
        RowVerdict::Different,
    );
}

/// A closure in a constructor initializer is counted among the types of the
/// constructor, and so has a key.
#[test]
fn a_closure_in_a_constructor_initializer_has_an_ordinal() {
    let one = "int f(int n) { struct C { int x; C(int v) : x([](int a) { return a + 1; }(v)) {} }; \
               C c(n); return c.x; }";
    let other = "int f(int n) { struct C { int x; C(int v) : x([](int a) { return a + 2; }(v)) {} }; \
                 C c(n); return c.x; }";
    all_are(&[(one, one)], RowVerdict::Equal);
    all_are(&[(one, other)], RowVerdict::Different);
}

/// A class first declared by an elaborated-type-specifier in a declaration
/// is not among the declarations of that statement, only in its lexical
/// list.
#[test]
fn a_class_first_named_in_a_declaration_has_an_ordinal() {
    let one = "bool f() { struct T *p = 0; return p == 0; }";
    let other = "bool f() { union T *p = 0; return p == 0; }";
    all_are(&[(one, one)], RowVerdict::Equal);
    all_are(&[(one, other)], RowVerdict::Different);
}

/// A member splice names a capture's field itself: the closure and the
/// position of the capture.
#[test]
fn a_splice_of_a_capture_writes_its_position() {
    let support = concat!("-I", env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let one = |closure: &str, i: u32| {
        format!(
            "#include \"kiln_meta.h\"
             constexpr auto all = std::meta::access_context::unchecked();
             int f(int v, int w) {{
               auto a = [v, w] {{ return v + w; }};
               auto b = [v, w] {{ return v + w; }};
               return {closure}.[:nonstatic_data_members_of(^^decltype({closure}), all)[{i}]:];
             }}"
        )
    };
    let args = ["-std=c++26", "-freflection", support];
    let (a0, a1, b0) = (one("a", 0), one("a", 1), one("b", 0));
    assert_eq!(
        row_verdicts("f", &args, &[(&a0, &a0), (&a0, &a1), (&a0, &b0)]),
        [RowVerdict::Equal, RowVerdict::Different, RowVerdict::Different]
    );
}

/// What the walk that numbers block-scope types does not meet has no key
/// (spec/sema.md, "Which entities get an ordinal"). A key alone does not
/// replace the definition.
#[test]
fn a_block_scope_entity_without_an_ordinal_is_unknown() {
    const LOCAL: &str = "unknown RefersToUnkeyable(Local)";
    let cases = [
        ("int f() { decltype([] { return 1; }) x; return x(); }", LOCAL),
        ("int f() { struct C : decltype([] { return 1; }) {}; C c; return c(); }", LOCAL),
        (
            "template<auto L> int u() { return L(); } int f() { return u<[] { return 1; }>(); }",
            LOCAL,
        ),
        ("bool f(void *p) { return static_cast<struct Tag *>(p) == 0; }", LOCAL),
        ("int f() { if (struct T *q = 0) return 1; return 0; }", LOCAL),
        (
            "int f() { int s = 0; template for (constexpr int v : {1, 2}) { \
             struct C { int g() { return 1; } }; C c; s = s + c.g(); } return s; }",
            LOCAL,
        ),
        (
            "int f() { struct C { friend struct D; int a; }; C c; c.a = 1; return c.a; }",
            "unknown Unkeyable(Local)",
        ),
        ("bool f() { return requires { [] { return 1; }(); }; }", "equal"),
        (
            "unsigned long f() { return sizeof([] { return 1; }); }",
            "unknown NotCovered(unwritten block-scope definition)",
        ),
        (
            "int f() { int s = 0; template for (constexpr int v : {1, 2}) { \
             enum E { e = 1 }; s = s + e + [] { return 1; }(); } return s; }",
            "equal",
        ),
    ];
    for (text, wanted) in cases {
        let v = row_verdicts("f", &["-std=c++26"], &[(text, text)]);
        assert_eq!(verdict_text(v[0]), wanted, "{text}");
    }
}

/// A type key alone says nothing about the definition in a skipped operand.
#[test]
fn an_unwritten_local_definition_prevents_equality() {
    let cases = [
        (
            "int f() { int a = 1, b = 2; return sizeof([a] { return a; }) + b; }",
            "int f() { int a = 1, b = 2; return sizeof([a,b] { return a+b; }) + b; }",
        ),
        (
            "int f() { return sizeof([] { struct L { int a; }; return L{}; }()); }",
            "int f() { return sizeof([] { struct L { int a; int b; }; return L{}; }()); }",
        ),
        (
            "int f() { return sizeof([x=1] { return x; }); }",
            "int f() { return sizeof([x=1L] { return x; }); }",
        ),
        (
            "int f(int a) { return sizeof([a] { return a; }); }",
            "int f(int a) { return sizeof([&a] { return a; }); }",
        ),
        (
            "int f() { int a=1,b=2; return __datasizeof([a] { return a; }) + b; }",
            "int f() { int a=1,b=2; return __datasizeof([a,b] { return a+b; }) + b; }",
        ),
        (
            "int f() { return sizeof([] { enum E : char { x }; return x; }()); }",
            "int f() { return sizeof([] { enum E : long { x }; return x; }()); }",
        ),
        (
            "struct P { int p; }; struct Q { int p; }; namespace std { class type_info; }
             const void *f() { return &typeid([] { struct L : P {}; return L{}; }()); }",
            "struct P { int p; }; struct Q { int p; }; namespace std { class type_info; }
             const void *f() { return &typeid([] { struct L : Q {}; return L{}; }()); }",
        ),
        (
            "int f() { return [] { return sizeof([x=1] { return x; }); }(); }",
            "int f() { return [] { return sizeof([x=1L] { return x; }); }(); }",
        ),
        (
            "int f() { return sizeof(({ struct L { int i; }; L{}; })); }",
            "int f() { return sizeof(({ struct L { long i; }; L{}; })); }",
        ),
        (
            "int f() { return sizeof(({ enum E : char { x }; x; })); }",
            "int f() { return sizeof(({ enum E : long { x }; x; })); }",
        ),
        (
            "bool f() { return noexcept([x=1] { return x; }); }",
            "bool f() { return noexcept([x=1L] { return x; }); }",
        ),
        (
            "void f() { struct L { int a = sizeof([x=1] { return x; }); }; }",
            "void f() { struct L { int a = sizeof([x=1L] { return x; }); }; }",
        ),
    ];
    let missing = RowVerdict::Unknown(
        EditSide::Before,
        UnknownReason::NotCovered(Uncovered::Fact("unwritten block-scope definition")),
    );
    all_are(&cases, missing);
    all_are(&cases.map(|(a, b)| (b, a)), missing);
}

/// The same for the rows that are no function's, and for a default argument
/// or default member initializer, whose stream is its own.
#[test]
fn an_unwritten_local_definition_prevents_equality_in_every_stream() {
    let missing = RowVerdict::Unknown(
        EditSide::Before,
        UnknownReason::NotCovered(Uncovered::Fact("unwritten block-scope definition")),
    );
    let uses = [
        ("var", "extern const unsigned long var = LAMBDA;"),
        ("f", "int def(int a = LAMBDA); int f() { return def(); }"),
        ("f", "int def(int a = LAMBDA); int f() { return def() + def(); }"),
        ("f", "struct S { int a = LAMBDA; }; int f() { return S{}.a; }"),
        ("S::a", "struct S { int a = LAMBDA; S(); }; S::S() {}"),
    ];
    for (row, text) in uses {
        let with = |closure: &str| text.replace("LAMBDA", closure);
        let (before, after) =
            (with("sizeof([x=1] { return x; })"), with("sizeof([x=1L] { return x; })"));
        all_of(row, &[(&before, &after), (&after, &before), (&before, &before)], missing);
        let (before, after) = (with("[] { return 1; }()"), with("[] { return 2; }()"));
        all_of(row, &[(&before, &before)], RowVerdict::Equal);
        all_of(row, &[(&before, &after)], RowVerdict::Different);
    }
}

/// A member with `used` inside a closure or function is emitted without a
/// use. A row that holds its definition through the digest of a shared
/// default argument counts, also when an earlier row wrote that stream.
#[test]
fn a_shared_stream_holds_its_definitions_for_every_row() {
    const HELD: &str = "int g(int a = [] { struct L { __attribute__((used)) static int k() \
                        { return 1; } }; return 1; }()) { return a; }";
    let unknown = "bool u() { g(); return static_cast<struct Tag *>(nullptr) == nullptr; }";
    let mut wrong = String::new();
    // `u` has no digest, so that `f` alone holds the member, from the cache.
    for (rows, unit) in [
        ("int f() { return g(); }", "equal"),
        ("int f() { return g(); } int h() { return g(); }", "equal"),
        ("int f() { if constexpr (false) return g(); else return 1; }", "equal"),
    ] {
        let text = format!("{HELD}\n{rows}\n");
        wrong += &inline_pair(&text, &text, &format!("unit {unit}\nequal f\n"));
        let text = format!("{HELD}\n{unknown}\n{rows}\n");
        let expect = "unit unknown\nequal f\nunknown RefersToUnkeyable(Local) u\n";
        wrong += &inline_pair(&text, &text, expect);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The live rows of a program and the rows each refers to, by name.
fn references(text: &str) -> Vec<(String, Vec<String>)> {
    references_with(&[], text)
}

fn references_with(args: &[&str], text: &str) -> Vec<(String, Vec<String>)> {
    let dir = scratch::scratch("outcome-references");
    let p = dir.join("unit.cpp");
    std::fs::write(&p, text).unwrap();
    let input = alone(&p, &[&["-std=c++23", "-Wno-everything"], args].concat());
    let report = run_front_end("kiln++", &input.line, FrontEndOptions::default(), |fe| {
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let name = |d: DeclId| name_of(&names, fe.ast, d);
        let all = row_references(fe.ast, fe.sm, &walker_config_of(fe), OutcomeMap::Identity);
        let entry = |RowReferences { decl, references }: &RowReferences| {
            (name(*decl), references.iter().map(|&d| name(d)).collect())
        };
        all.iter().map(entry).collect()
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?} in {text}", report.first_error);
    report.value.unwrap()
}

/// Every live row whose name starts with `row` refers to each of `wanted`,
/// and there is one.
fn refer_to(text: &str, row: &str, wanted: &[&str]) {
    let all = references(text);
    let mut rows = all.iter().filter(|(n, _)| n.starts_with(row)).peekable();
    assert!(rows.peek().is_some(), "no live row {row} in {text}\n{all:?}");
    for (name, refs) in rows {
        for w in wanted {
            assert!(refs.iter().any(|r| is_named(r, w)), "{name} not to {w} in {text}\n{refs:?}");
        }
    }
}

/// A row that names a closure or local class it does not define refers to
/// the rows that hold the definition. For one in a default argument these
/// are the rows of the callers.
#[test]
fn a_row_that_names_a_local_type_refers_to_the_rows_that_define_it() {
    let pair = |name: &str| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome").join(name);
        std::fs::read_to_string(dir).unwrap()
    };
    refer_to(&pair("block-named-default/before.cpp"), "h<", &["f"]);
    refer_to(&pair("block-named-block-declaration/before.cpp"), "h<", &["f"]);
    refer_to(&pair("block-named-class/before.cpp"), "mk<", &["f"]);
    refer_to(&pair("block-named-class/before.cpp"), "V<", &["f"]);
    refer_to(&pair("block-named-member-function/before.cpp"), "h<", &["f"]);
    refer_to(&pair("block-sort-closure/before/a.cpp"), "std::sort<", &["f"]);
    refer_to(&pair("block-returned-closure/before.cpp"), "f", &["mk"]);
    refer_to(&pair("block-returned-closure-size/before.cpp"), "f", &["mk"]);
    refer_to(&pair("block-generic-two-templates/before.cpp"), "one<", &["f"]);
    refer_to(&pair("block-generic-two-templates/before.cpp"), "two<", &["f"]);
    // In a discarded statement `mk` is no reference. The key of its closure
    // names it, and that key is made for `f1` and found for `f2`.
    let discarded = "inline auto mk() { return [n = 1] { return n; }; }
        int f1() { if constexpr (false) return (int)sizeof(mk()); else return 1; }
        int f2() { if constexpr (false) return (int)sizeof(mk()); else return 1; }";
    refer_to(discarded, "f1", &["mk"]);
    refer_to(discarded, "f2", &["mk"]);
}

const DEFAULT_H: &str = "template<class T> auto h(T t) { return sizeof(t); }
    void g(int x = h([a = 1] { return a; })) {}";

/// All rows that use a default argument define what is in it, whichever
/// wrote its stream.
#[test]
fn every_user_of_a_default_argument_defines_its_closures() {
    refer_to(
        &format!("{DEFAULT_H} void f1() {{ g(); }} void f2() {{ g(); g(); }}"),
        "h<",
        &["f1", "f2"],
    );
    // The type is in the key of `k` alone, and that key is made for `h`
    // before `k` has its row.
    let key_only = "template<class T> int k() { return 0; }
        template<class T> int h(T) { return k<T>(); }
        void g(int x = h([a = 1] { return a; })) {} void f() { g(); }";
    refer_to(key_only, "k<", &["f"]);
    refer_to(key_only, "h<", &["f"]);
    // In a discarded statement `mk` is no reference, but the key of its
    // closure is in the stream both rows share.
    let discarded = "inline auto mk() { return [n = 1] { return n; }; }
        void g(int x = [] { if constexpr (false) return (int)sizeof(mk()); else return 1; }()) {}
        void f1() { g(); } void f2() { g(); }";
    refer_to(discarded, "f1", &["mk"]);
    refer_to(discarded, "f2", &["mk"]);
    // A shared stream inside another names what the inner one names.
    let nested = "template<class T> int h(T) { return 1; }
        int i(int x = h([a = 1] { return a; })) { return x; }
        void g(int x = i()) {} void f1() { g(); } void f2() { i(); g(); }";
    refer_to(nested, "h<", &["f1", "f2"]);
}

/// [temp.arg.nontype]. The specialization key identifies the object.
/// Its row must still contribute its initializer and type, even for a
/// reflection or a parameter type where the function never reads it.
#[test]
fn an_internal_object_in_a_template_argument_keeps_its_row_live() {
    let mut wrong = String::new();
    for target in TARGETS {
        for (param, prefix) in [("const auto &", ""), ("const auto *", "&"), ("auto", "^^")] {
            let before = format!(
                "namespace old {{
                   static constexpr int x = 8;
                   template<{param} V> struct Box {{}};
                   void take(Box<{prefix}x>) {{}}
                   void use() {{ take({{}}); }}
                 }}"
            );
            let moved = before.replace("old", "app");
            let mut expect = format!(
                "move old -> app\nargs -std=c++26 -freflection {target}\nunit different\ndifferent old::x"
            );
            wrong += &inline_pair(&before, &moved.replace("= 8", "= 9"), &expect);

            // The deduced pointer or reference type changes with x.
            // The type of the reflection stays the same.
            if prefix != "^^" {
                let _ = write!(
                    expect,
                    "\nremoved old::Box<{prefix}old::x>\nadded app::Box<{prefix}app::x>\n\
                     removed old::take\nadded app::take\ndifferent old::use"
                );
            }
            wrong += &inline_pair(&before, &moved.replace("int x", "unsigned x"), &expect);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A row whose key or stream has a value in a template argument refers to
/// what the symbol name of the value follows from and its key does not say:
/// the class of an object, the declaration a pointer or reference is to, and
/// the classes a converted pointer to member passes.
#[test]
fn a_row_that_holds_a_value_refers_to_its_class() {
    const S: &str = "struct S { int x = 0; int y = 5; }; template <S V> int f() { return 1; }
        template <S V> struct Box;";
    let one =
        |rest: &str, row: &str, wanted: &[&str]| refer_to(&format!("{S} {rest}"), row, wanted);
    // From the row's own key, from the stream, and for the second user from
    // the table of keys.
    one("int g() { return f<S{}>(); }", "f<", &["S"]);
    one("int g() { return f<S{}>(); } int h() { return f<S{}>(); }", "g", &["S"]);
    one("int g() { return f<S{}>(); } int h() { return f<S{}>(); }", "h", &["S"]);
    one("void h(Box<S{}> *); void g() { h(nullptr); }", "h", &["S"]);
    // From a stream that two rows share.
    let shared = "int d(int a = f<S{}>()) { return a; } int g() { return d(); }
        int h() { return d(); }";
    one(shared, "g", &["S"]);
    one(shared, "h", &["S"]);
    // The class of an element, and of an object that a value points to.
    one(
        "struct A { S s[2]; }; template <A V> int a() { return 1; } int g() { return a<A{}>(); }",
        "a<",
        &["A"],
    );
    one(
        "template <const S *P> int p() { return 1; } template <S V> int q() { return p<&V>(); }
         int g() { return q<S{}>(); }",
        "p<",
        &["S"],
    );
    one(
        "extern S s; template <int *P> int p() { return 1; } int g() { return p<&s.y>(); }",
        "p<",
        &["s"],
    );
    one(
        "extern S s; template <int &P> int p() { return 1; } int g() { return p<s.y>(); }",
        "p<",
        &["s"],
    );
    one(
        "struct R { int *p; }; extern S s; template <R V> int r() { return 1; }
         int g() { return r<R{&s.y}>(); }",
        "r<",
        &["R", "s"],
    );
    one(
        "struct A { int a; }; struct M : A, S {}; struct D : A, M {};
         template <int D::*P> int m() { return 1; }
         int g() { return m<static_cast<int D::*>(&S::y)>(); }",
        "m<",
        &["S", "M", "D"],
    );
}

/// So does one whose key has a pointer into a temporary object that a
/// structured binding keeps: the key has the binding and the type's name.
#[test]
fn a_row_that_points_into_a_temporary_refers_to_its_class() {
    let text = "namespace std { template <class> struct tuple_size;
          template <__SIZE_TYPE__, class> struct tuple_element; }
        struct S { int x = 0; int y = 0; }; struct T {};
        template <> struct std::tuple_size<T> { static constexpr __SIZE_TYPE__ value = 1; };
        template <> struct std::tuple_element<0, T> { using type = S; };
        template <__SIZE_TYPE__ I> S get(T) { return S{}; }
        static auto [a] = T{};
        template <const int *P> struct B; void h(B<&a.y> *); void g() { h(nullptr); }";
    refer_to(text, "h(", &["S"]);
}

/// The class of a value can be one that the compiler predeclares, as
/// `va_list` on aarch64. It has no row, and a value does not give it one.
#[test]
fn a_value_of_a_predeclared_class_makes_no_row() {
    let text = "template <__builtin_va_list V> int f() { return 1; }
        int g() { return f<__builtin_va_list{}>(); }";
    let all = references_with(&["--target=aarch64-unknown-linux-gnu"], text);
    assert!(all.iter().any(|(row, _)| row.starts_with("f<")), "{all:?}");
    assert!(!all.iter().any(|(row, _)| row == "std::__va_list"), "{all:?}");
}

/// Values that only a reflection query makes. A pointer to the first element
/// of a static array has the array as its object: the row refers to the class
/// of the elements. The type of an anonymous union's member is the union,
/// whose facts are in the row of the class around it. Each edit changes a
/// letter of the symbol name of `h`, as `Li1E` to `Lj1E`.
#[test]
fn a_value_from_a_reflection_query_refers_to_its_class() {
    let support = concat!("-I", env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let array = |member: &str| {
        format!(
            "#include \"kiln_meta.h\"
             struct I {{ {member} x = 1; }};
             consteval I const *mk() {{ I a[2] = {{}}; return std::define_static_array(a).data(); }}
             template <const I *P> struct B; void h(B<mk()> *); void g() {{ h(nullptr); }}"
        )
    };
    let union = |member: &str| {
        format!(
            "#include \"kiln_meta.h\"
             struct S {{ union {{ {member} a; int b; }}; }};
             using U = [: std::meta::type_of(std::meta::nonstatic_data_members_of(
                 ^^S, std::meta::access_context::unchecked())[0]) :];
             template <U V> struct B; void h(B<U{{1}}> *); void g() {{ h(nullptr); }}"
        )
    };
    let mut wrong = String::new();
    for (one, two) in [(array("int"), array("unsigned")), (union("int"), union("unsigned"))] {
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let target = format!("--target={target}");
            let args = ["-std=c++26", "-freflection", support, target.as_str()];
            wrong += &unit_verdicts(&args, &[(&one, &two)], UnitVerdict::Different);
            wrong += &unit_verdicts(&args, &[(&one, &one)], UnitVerdict::Equal);
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The key of a pointer or reference to a subobject has the offset, which
/// the symbol name spells: a member before it that grows makes another
/// entity. A pair of `tests/outcome/` cannot say so, since both entities
/// print as `f<&t.b>`.
#[test]
fn a_moved_subobject_changes_the_unit() {
    for (param, arg) in [("int *", "&t.b"), ("int &", "t.b")] {
        let text = |member: &str| {
            format!(
                "struct T {{ {member}; int b; }}; extern T t;
                 template <{param}P> int f() {{ return 1; }} int g() {{ return f<{arg}>(); }}"
            )
        };
        let (one, two) = (text("int a"), text("int a[2]"));
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let target = format!("--target={target}");
            let args = [target.as_str()];
            let wrong = unit_verdicts(&args, &[(&one, &two)], UnitVerdict::Different)
                + &unit_verdicts(&args, &[(&one, &one)], UnitVerdict::Equal);
            assert!(wrong.is_empty(), "\n{wrong}");
        }
    }
}

/// The definition of a type that a row names is owed by a row that is
/// itself unknown, or by none for a type without one. The pair
/// `block-named-unheld` has one that no row holds.
#[test]
fn a_named_type_does_not_make_every_row_unknown() {
    let mut wrong = String::new();
    // `mk` is unknown and `f` refers to it.
    let text = "inline auto mk() { (void)static_cast<struct Tag *>(nullptr); return [n = 1] { return n; }; }
        int f() { return sizeof(mk()); }";
    wrong +=
        &inline_pair(text, text, "unit unknown\nequal f\nunknown RefersToUnkeyable(Local) mk()\n");
    refer_to(text, "f", &["mk"]);
    // No definition is owed for an incomplete type.
    let text = "template<class T> struct S {}; void f() { struct L; S<L *> s; }";
    wrong += &inline_pair(text, text, "unit equal\nequal f\n");
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The row around a member that the unit emits without a use holds its body
/// and is different. The member has no row of its own: one that said only
/// that the member is declared would be equal.
#[test]
fn a_forced_local_member_is_in_the_row_around_it_alone() {
    let dir = scratch::scratch("forced-members");
    let read = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap();
        side(&alone(&p, &["-std=c++23", "-Wno-everything"]), &Map::Identity).unwrap()
    };
    let used = "struct L { __attribute__((used)) static void k() { sink = 1; } };";
    for (text, row) in [
        ("inline void f() { @ }", "f"),
        ("inline void f() { @ L::k(); }", "f"),
        ("inline void f() { auto l = [] { @ return 0; }; }", "f"),
        ("struct S { void f() { @ } };", "S::f"),
        (
            "template<class T> struct S { void f() { @ } }; inline void u() { S<long> s; s.f(); }",
            "S<long>::f",
        ),
        ("inline int v = [] { @ return 0; }();", "v"),
    ] {
        for member in [used.to_owned(), used.replace("used", "constructor")] {
            let a = format!("int sink; {}", text.replace('@', &member));
            let (one, two) = (read("before.cpp", &a), read("after.cpp", &a.replace("= 1", "= 2")));
            for (left, right) in [(&one, &two), (&two, &one)] {
                let c = compare(&left.outcome, &right.outcome);
                let found = rows(&c, left, right, false);
                assert_eq!(c.unit, UnitVerdict::Different, "{a}\n{found:?}");
                let around = |(n, v, live): &(String, String, bool)| {
                    *live && v == "different" && is_named(n, row)
                };
                assert!(found.iter().any(around), "{a}\n{found:?}");
                assert!(found.iter().all(|(n, _, _)| !n.contains("L::k")), "{a}\n{found:?}");
            }
        }
    }
}

/// What a template has not been instantiated with is not emitted, so no row
/// has to hold it.
#[test]
fn a_member_no_code_is_emitted_for_needs_no_row() {
    const L: &str = "struct L { __attribute__((used)) static int k() { return 1; } };";
    let same = [
        format!("template<class T> void t() {{ {L} }} int f() {{ return 1; }}"),
        format!("template<class T> struct S {{ void m() {{ {L} }} }}; S<int> *p; S<int> s;"),
        format!(
            "template<class T> void t(int = [] {{ {L} return 1; }}()); int f() {{ return 1; }}"
        ),
        format!("int f() {{ auto g = [](auto) {{ {L} }}; return 1; }}"),
        format!(
            "template<class T> int t() {{ if constexpr (sizeof(T) == 9) {{ {L} }} return 1; }} int f() {{ return t<int>(); }}"
        ),
        "int f() { struct L { int k(); }; return 1; }".to_owned(),
    ];
    let cases: Vec<(&str, &str)> = same.iter().map(|s| (&**s, &**s)).collect();
    units_are(&cases, UnitVerdict::Equal);
}

/// A closure in the initializer of a variable template or in a default
/// argument of a function template is created twice: once for the template,
/// for which no code is emitted, and once for the instantiation, whose row
/// defines it. Only the second is owed.
#[test]
fn a_closure_of_a_template_is_owed_for_its_instantiations_alone() {
    let uses = [
        "template<class T> inline int x = [] { BODY }(); int f() { return x<int>; }",
        "template<class T> inline int x = [] { BODY }(); int f() { return x<int> + x<long>; }",
        "template<class T> auto x = [] { BODY }; int f() { return x<int>(); }",
        "template<class T> int g(int x = [] { BODY }()) { return x; } int f() { return g<int>(); }",
        "template<class T> int g(int x = [] { BODY }()) { return x; }
         int f() { return g<int>() + g<long>(); }",
        "template<class T> struct S { template<class U> static inline int x = [] { BODY }(); };
         int f() { return S<int>::x<int> + S<int>::x<long>; }",
        "template<class T> struct S { template<class U> static int g(int x = [] { BODY }())
         { return x; } }; int f() { return S<int>::g<int>() + S<long>::g<int>(); }",
        "template<class T> struct S { static int g(int x = [] { BODY }()) { return x; } };
         int f() { return S<int>::g(); }",
        "template<class T> inline int x = [] { return [] { BODY }(); }(); int f() { return x<int>; }",
    ];
    let bodies = [
        ("struct L { int v = 1; }; return L{}.v;", "v = 1", "v = 2"),
        (
            "struct L { __attribute__((used)) static int k() { return 1; } }; return 0;",
            "return 1",
            "return 2",
        ),
        ("struct L { virtual int k() { return 1; } }; L l; return l.k();", "return 1", "return 2"),
        (
            "struct L { static int k() { int a[2] = {1}; return a[0]; } }; return L::k();",
            "{1}",
            "{2}",
        ),
    ];
    let texts: Vec<(String, String)> = uses
        .iter()
        .flat_map(|u| {
            bodies.iter().map(move |(body, from, to)| {
                (u.replace("BODY", body), u.replace("BODY", &body.replace(from, to)))
            })
        })
        .collect();
    // With two instantiations, the order of the retained members is
    // unknown even for the same program. Their rows must still agree.
    let (retained, mut same): (Vec<_>, Vec<_>) = texts
        .iter()
        .map(|(b, _)| (b.as_str(), b.as_str()))
        .partition(|(b, _)| b.contains("<long>") && b.contains("__attribute__((used))"));
    assert_eq!(retained.len(), 4);
    let plain = "template<class T> int g() { return [] { return 1; }(); }
                 int f() { return g<int>() + g<long>(); }";
    same.push((plain, plain));
    let edited: Vec<(&str, &str)> = texts.iter().map(|(b, a)| (&**b, &**a)).collect();
    let mut wrong = String::new();
    for std in ["-std=c++20", "-std=c++23", "-std=c++26"] {
        wrong += &check_units(&[std], &retained, |c| {
            let reason = UnknownReason::NotCovered(Uncovered::Fact(
                "order of retained members of instantiated local classes",
            ));
            c.unit == UnitVerdict::Unknown(Some((EditSide::Before, reason)))
                && c.rows.iter().all(|r| !r.live || r.verdict == RowVerdict::Equal)
        });
        wrong += &unit_verdicts(&[std], &same, UnitVerdict::Equal);
        wrong += &unit_verdicts(&[std], &edited, UnitVerdict::Different);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The unit emits a member of a local class in a module purview if it is not
/// inline, and the vtable of the class. A class that has neither is not owed,
/// and neither is one for which nothing at all is emitted.
#[test]
fn a_local_class_in_a_module_purview_is_owed_for_its_code_alone() {
    let module = |text: &str| format!("export module m;\n{text}");
    let same = [
        "static_assert([] { struct P { int a; }; return P{1}.a == 1; }());
         export int h() { return 1; }",
        "export using T = decltype([] { struct L { int v; }; return 0; }());",
        "export void g(int x = [] { struct L { int v = 1; }; return L{}.v; }()) {}",
        "export struct S { void g(int x = [] { struct L { int v = 1; }; return L{}.v; }()) {} };",
    ]
    .map(module);
    let mut wrong = String::new();
    let same: Vec<(&str, &str)> = same.iter().map(|s| (&**s, &**s)).collect();
    wrong += &unit_verdicts(&["-std=c++23"], &same, UnitVerdict::Equal);
    // Nothing uses the function around these, and their code is emitted.
    let emitted = [
        "int k() { return 1; }",
        "static int k() { return 1; }",
        "__attribute__((used)) int k() { return 1; }",
        "virtual int k() { return 1; }",
        "constexpr virtual int k() { return 1; }",
        "inline virtual int k() { return 1; }",
        "struct M { constexpr virtual int k() { return 1; } };",
        "operator int() { return 1; }",
    ];
    let edited: Vec<(String, String)> = emitted
        .iter()
        .flat_map(|m| {
            [
                "inline void f() { struct L { @ }; }",
                "inline int v = [] { struct L { @ }; return 0; }();",
            ]
            .map(|around| module(&around.replace('@', m)))
        })
        .map(|b| (b.clone(), b.replace("return 1", "return 2")))
        .collect();
    let edited: Vec<(&str, &str)> = edited.iter().map(|(b, a)| (&**b, &**a)).collect();
    wrong += &unit_verdicts(&["-std=c++23"], &edited, UnitVerdict::Different);
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// No row writes the default argument of a member function that nothing
/// calls, but the unit emits the code of a local class in it.
#[test]
fn emitted_code_in_an_unused_default_argument_is_unknown() {
    let cases = ["int k() { return 1; }", "constexpr virtual int k() { return 1; }"].map(|m| {
        let b = format!(
            "export module m; export struct S {{ void g(int x = [] {{ struct L {{ {m} }}; return 0; }}()) {{}} }};"
        );
        let a = b.replace("return 1", "return 2");
        (b, a)
    });
    let cases: Vec<(&str, &str)> = cases.iter().map(|(b, a)| (&**b, &**a)).collect();
    let wrong = unit_verdicts(&["-std=c++23"], &cases, UnitVerdict::Unknown(None));
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Kiln accepts a non-static member without an object in an evaluated
/// typeid operand today. If that becomes an error, this pair needs a
/// different form. The walked glvalue has type P, and neither an object
/// nor a pointer-to-member names the closure.
#[test]
fn a_capture_field_reference_writes_its_closure() {
    let support = concat!("-I", env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let one = |closure: &str| {
        format!(
            "#include \"kiln_meta.h\"
             constexpr auto all = std::meta::access_context::unchecked();
             namespace std {{ class type_info; }}
             struct P {{ virtual int g(); }};
             const void *f(P v) {{
               auto a = [v] {{}};
               auto b = [v] {{}};
               return &typeid([:nonstatic_data_members_of(^^decltype({closure}), all)[0]:]);
             }}"
        )
    };
    let args = ["-std=c++26", "-freflection", support];
    let (a, b) = (one("a"), one("b"));
    assert_eq!(
        row_verdicts("f", &args, &[(&a, &a), (&a, &b), (&b, &a)]),
        [RowVerdict::Equal, RowVerdict::Different, RowVerdict::Different]
    );
}

/// The key identifies the union by its place in Box. A change in the
/// definition belongs to the class row, not to a use of the first field.
#[test]
fn a_function_can_name_an_unnamed_member_type() {
    let a = "struct Box { union { int a; long b; } u; }; int f(Box& x) { return x.u.a; }";
    let b = a.replace("long b", "int b");
    all_are(&[(a, a), (a, &b), (&b, a)], RowVerdict::Equal);
}

#[test]
fn unnamed_member_types_follow_the_enclosing_class() {
    let nested =
        "struct Box { union Child { struct { const char *ptr; unsigned long length; } data; } u; };
                  unsigned long f(Box& x) { return x.u.data.length; }";
    let aligned = "struct Box { struct __attribute__((aligned)) {} pad; };
                   void f(Box& x) { (void)x.pad; }";
    let enumeration = "struct Box { enum { N = 4 }; }; int f() { return Box::N; }";
    let local = "int f() { struct C { union { int a; long b; } u; }; C x; return x.u.a; }";
    let template = "template<class T> struct C { union { T a; long b; } u; };
                    int f(C<int>& x) { return x.u.a; }";
    let linkage = "typedef struct { int a; } X; int f(X &x) { return x.a; }";
    all_are(
        &[nested, aligned, enumeration, local, template, linkage].map(|s| (s, s)),
        RowVerdict::Equal,
    );

    // The field and the selected union member keep their names. Only
    // the union's ordinal in the containing class changes.
    let one =
        "struct Box { union { int a; } u; union { int a; } v; }; int f(Box& x) { return x.u.a; }";
    let two =
        "struct Box { union { int a; } v; union { int a; } u; }; int f(Box& x) { return x.u.a; }";
    all_are(&[(one, two), (two, one)], RowVerdict::Different);
}

// Inserting either declaration changes Box. The union keeps the same
// ordinal in the key that f uses to read u.b in both directions.
fn same_union_position_after(member: &str) {
    let a = "struct Box { union { int b; } u; }; int f(Box& x) { return x.u.b; }";
    let b = a.replace("union", &format!("{member} union"));
    all_are(&[(a, &b), (&b, a)], RowVerdict::Equal);
}

#[test]
fn non_tags_do_not_take_an_unnamed_member_position() {
    let bit_fields = ["int : 3;", "int : 0;"].map(|p| (p, RowVerdict::Different));
    let no_fields = ["static_assert(true);", "friend void q();", "friend struct Q;"]
        .map(|p| (p, RowVerdict::Equal));
    for (prefix, wanted) in bit_fields.into_iter().chain(no_fields) {
        same_union_position_after(prefix);
        // The place of a member without a name counts every field.
        let a = "struct Box { union { int b; }; }; int f(Box& x) { return x.b; }";
        let b = a.replace("union", &format!("{prefix} union"));
        all_are(&[(a, &b), (&b, a)], wanted);
    }
}

#[test]
fn anonymous_unions_in_other_scopes_keep_their_owners() {
    let ns = "static union { int u; long q; }; int f() { return u; }";
    let why = "unknown NotCovered(anonymous union outside a class)";
    assert_eq!(verdict_text(verdicts(&[(ns, ns)])[0]), why);
    let two = format!("static union {{ int v; long w; }}; {ns}");
    assert_eq!(verdict_text(verdicts(&[(ns, &two)])[0]), why);
    let block = "int f() { union { int p; long q; }; p = 2; return p; }";
    all_are(&[(block, block)], RowVerdict::Equal);
    let local = "int f() { struct C { union { int a; int b; }; }; C c; c.a = 1; return c.a; }";
    all_are(&[(local, local)], RowVerdict::Equal);
    let changed = local.replace("int b;", "long b;");
    all_are(&[(local, &changed), (&changed, local)], RowVerdict::Different);
}

/// The constructor of `Held` is live: `f` runs it. Its initializer names the
/// injected member of the anonymous class.
#[test]
fn a_live_constructor_initializes_a_member_of_an_anonymous_class() {
    let a = "struct Held { union { int x : 3; int y; }; Held() : x() {} int get() const { return x; } };
             int f() { Held e; return e.get(); }";
    let nested = "struct Held { union { struct { int x; int y; }; int z; }; Held() : x() {}
                  int get() const { return x; } }; int f() { Held e; return e.get(); }";
    let same = [(a, a), (nested, nested)];
    rows_are("Held::Held", &[], &same, RowVerdict::Equal);
    units_are(&same, UnitVerdict::Equal);
    let (other, order) =
        (a.replace("x()", "y()"), a.replace("int x : 3; int y;", "int y; int x : 3;"));
    let inner = nested.replace("int x; int y;", "int y; int x;");
    let changed = [(a, &*other), (a, &*order), (nested, &*inner)];
    rows_are("Held::Held", &[], &changed, RowVerdict::Different);
    units_are(&changed, UnitVerdict::Different);
    // The width is in the class row, which both functions refer to.
    let width = a.replace("x : 3", "x : 4");
    rows_are("Held::Held", &[], &[(a, &width)], RowVerdict::Equal);
    rows_are("Held", &[], &[(a, &width)], RowVerdict::Different);
    units_are(&[(a, &width)], UnitVerdict::Different);
}

/// A reader names the member by its place in the class: the class row says
/// what the anonymous record is.
#[test]
fn the_class_row_holds_the_anonymous_records_direct_fields() {
    let a = "struct Box { union { int x; int y; }; }; int f(Box& v) { return v.x + v.x; }";
    for b in [
        a.replace("union", "struct"),
        a.replace("int y", "long y"),
        a.replace("int y", "mutable int y"),
        a.replace("int y", "int z"),
        a.replace("int y", "int y = 1"),
        a.replace("union", "union __attribute__((packed))"),
    ] {
        rows_are("Box", &[], &[(a, &b), (&b, a)], RowVerdict::Different);
        all_are(&[(a, &b), (&b, a)], RowVerdict::Equal);
        units_are(&[(a, &b), (&b, a)], UnitVerdict::Different);
    }
    // The place itself is another one.
    let b = a.replace("union", "union { int z; } u; union");
    all_are(&[(a, &b), (&b, a)], RowVerdict::Different);
}

#[test]
fn a_typedef_named_record_does_not_shift_an_unnamed_union() {
    same_union_position_after("typedef struct { int a; } X;");
}

#[test]
fn a_closure_does_not_shift_an_unnamed_union() {
    same_union_position_after("static inline int m = []{ return 1; }();");
}

#[test]
fn an_unnamed_member_type_moves_with_its_class() {
    let before = "namespace old { struct A { union { int a; long b; } u; }; }
                  int f(old::A& x) { return x.u.a; }";
    let after = before.replace("old", "app");
    let wrong = inline_pair(
        before,
        &after,
        "move old -> app: A
         unit equal
         equal old::A
         equal old::A::(unnamed union at before.cpp:1:28)
         equal f",
    );
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_namespace_variable_names_its_type_in_unit_keys() {
    for text in [
        "struct { int a; } obj; int f() { return obj.a; }",
        "static union { int a; long b; } u; int f() { return u.a; }",
    ] {
        assert_eq!(verdicts(&[(text, text)])[0], RowVerdict::Equal);
    }
}

/// A condition on the declaration names its own parameter, even though
/// the body declares another name for that position.
#[test]
fn a_parameter_in_an_earlier_attribute_is_local_to_the_row() {
    let text = r#"
        int f(int x) __attribute__((diagnose_if(x > 0, "positive", "warning")));
        int f(int y) { return y; }
    "#;
    all_are(&[(text, text)], RowVerdict::Equal);
}

/// A constructor specialization can name its array parameter in an
/// attribute before its initializer list.
#[test]
fn an_instantiated_constructor_attribute_names_its_parameter() {
    let text = r#"
        struct Base { constexpr Base(const char *, unsigned long) {} };
        struct L : Base {
            template<unsigned long N> constexpr L(const char (&s)[N])
                __attribute__((enable_if(__builtin_strlen(s) == N - 1, "length")))
                : Base(s, N - 1) {}
        };
        L value("abcdefgh");
    "#;
    for std in ["-std=gnu++17", "-std=gnu++23"] {
        let row = row_verdicts("L::L<9>", &[std], &[(text, text)]);
        assert_eq!(row, [RowVerdict::Equal]);
    }
}

#[test]
#[should_panic(expected = "name one overload in stay f")]
fn an_overloaded_stay_needs_its_parameters() {
    let dir = scratch::scratch("outcome-ambiguous-stay");
    let p = dir.join("test.cpp");
    std::fs::write(&p, "namespace old { int f(int); int f(char); }").unwrap();
    let e = parse_expect("move old -> app\nstay f\nunit equal", false);
    side(&alone(&p, &[]), &e.map).unwrap();
}

#[test]
fn retained_arguments_preclude_an_inverse_even_without_a_removed_row() {
    let dir = scratch::scratch("outcome-stay-inverse");
    let path = dir.join("test.cpp");
    std::fs::write(
        &path,
        "namespace old { template<class T> int size(T v) { return v; } }
        int one() { return old::size(1); }",
    )
    .unwrap();
    let e = parse_expect("move old -> app: size\nstay size<int>\nunit equal", false);
    let before = side(&alone(&path, &[]), &e.map).unwrap();
    let same = compare(&before.outcome, &before.outcome);
    assert!(e.map.inverse(&before, &same).is_none());
}

/// Compare the two spellings in both orders. A default can have no
/// caller, so an unknown in a particular row matters as well as the unit.
fn unknown_pair(a: &str, b: &str, name: &str, reason: &str) {
    row_and_unit(a, b, name, reason, UnitVerdict::Unknown(None));
}

fn row_and_unit(a: &str, b: &str, name: &str, reason: &str, unit: UnitVerdict) {
    let dir = scratch::scratch("default-sites");
    let read = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap();
        side(&alone(&p, &["-std=c++23", "-Wno-everything"]), &Map::Identity).unwrap()
    };
    let (one, two) = (read("before.cpp", a), read("after.cpp", b));
    for (left, right) in [(&one, &two), (&two, &one)] {
        let c = compare(&left.outcome, &right.outcome);
        let found = rows(&c, left, right, false);
        assert_eq!(c.unit, unit, "{a}\n{found:?}");
        assert!(
            found.iter().any(|(n, v, live)| *live && n.contains(name) && v == reason),
            "{a}\n{found:?}"
        );
    }
}

/// A specialization names the closure by its place, so its row alone is
/// equal. The caller writes the default and is different, and the
/// specialization refers to it.
#[test]
fn a_default_argument_does_not_define_its_closure_in_a_specialization() {
    let unknown_pair = |a: &str, b: &str, name, why| {
        row_and_unit(a, b, name, why, UnitVerdict::Different);
        row_and_unit(a, b, "f(", "different", UnitVerdict::Different);
    };
    let h = "template<class T> auto h(T t) { return sizeof(t); } ";
    let why = "equal";
    for code in [
        "void g(int x = h([a=1]{return a;})) {} void f() { g(); }",
        "struct S { void m(int x = h([a=1]{return a;})); }; void S::m(int) {} void f(S& s){ s.m(); }",
        "int f() { int k(int x = h([a=1]{return a;})); return k(); }",
    ] {
        let a = format!("{h}{code}");
        unknown_pair(&a, &a.replace("a=1", "a=1L"), "h<", why);
    }
    // Only the key of k<T> names the closure. It was requested already
    // while walking h, so a cache hit must carry the same information.
    let a = "template<class T> int k() { return 0; }
             template<class T> int h(T) { return k<T>(); }
             void g(int x = h([a=1]{return a;})) {} void f() { g(); }";
    unknown_pair(a, &a.replace("a=1", "a=1L"), "k<", why);

    let a = "template<class T> struct V { V(T a): t(a) {} virtual ~V() {} T t; };
             template<class T> V<T>* mk(T t) { return new V<T>(t); }
             void g(void* x = mk([a=1] { return a; })) {} void f() { g(); }";
    let b = a.replace("a=1", "a=1L");
    unknown_pair(a, &b, "V<", why);
    unknown_pair(a, &b, "::~V()", why);
}

/// The stream that the uses of a default share defines its closures, for
/// the first use and for the next.
#[test]
fn a_use_of_a_default_argument_holds_its_closure() {
    let h = "template<class T> auto h(T t) { return sizeof(t); }";
    let a = format!(
        "{h} void g(int x = h([a=1]{{return a;}})) {{}} void f() {{ g(); g(); }} void z() {{ g(); }}"
    );
    for row in ["f", "z"] {
        rows_are(row, &["-std=c++23"], &[(&a, &a)], RowVerdict::Equal);
        let b = a.replace("a=1", "a=1L");
        rows_are(row, &["-std=c++23"], &[(&a, &b), (&b, &a)], RowVerdict::Different);
    }
}

/// The unit emits something that no live row has written.
const NO_ROW: &str = "unknown NotCovered(emitted block-scope definition held by no row)";

const USED_MEMBER: &str = "struct L { __attribute__((used)) static int k() { return 1; } };";

#[test]
fn unused_defaults_can_still_emit_a_definition() {
    let why = NO_ROW;
    for (text, row) in [
        ("void g(int x = @) {}", "g(int)"),
        ("void g(int x = @); void g(int) {}", "g(int)"),
        ("struct S { void m(int x = @); }; void S::m(int) {}", "S::m(int)"),
        // Without a body the function has no row: the member is reported.
        ("void g(int x = @);", "L::k()"),
        ("int f() { int k(int x = @); return 0; }", "L::k()"),
        ("void g() { auto a = [](int x = @) {}; }", "g()"),
        ("void g(int x = [] { return @; }()) {}", "g(int)"),
        ("void g(int x = [](int y = @) { return y; }()) {}", "g(int)"),
    ] {
        let a = text.replace('@', &format!("[] {{ {USED_MEMBER} return L::k(); }}()"));
        unknown_pair(&a, &a.replace("return 1;", "return 2;"), row, why);
    }
    let text = "void g(int x = []() __attribute__((used)) { return 1; }()) {}";
    unknown_pair(text, &text.replace('1', "2"), "g(int)", why);
    // Nothing is emitted for an enumeration.
    let text = "void g(int x = [] { enum E { n = 1 }; return n; }()) {}";
    units_are(&[(text, &text.replace('1', "2"))], UnitVerdict::Equal);
}

#[test]
fn a_plain_default_closure_is_in_the_rows_of_its_callers() {
    let a = "void g(int v = []{return 1;}()) {} void f() { g(); } void z() { g(); }";
    let b = a.replace("return 1;", "return 2;");
    let wrong = inline_pair(
        a,
        &b,
        "identity
        unit different
        equal g
        different f
        different z",
    );
    assert!(wrong.is_empty(), "{wrong}");
    let unused = "void g(int v = []{return 1;}());";
    assert!(inline_pair(unused, unused, "identity\nunit equal").is_empty());
}

#[test]
fn a_forced_local_member_outside_a_numbered_body_is_not_equal() {
    // The default of a template parameter is a pattern: nothing is emitted.
    let text =
        "template<class T = decltype([] { @ return 0; })> struct S {};".replace('@', USED_MEMBER);
    units_are(&[(&text, &text.replace("return 1;", "return 2;"))], UnitVerdict::Equal);
    for text in [
        "void f() noexcept([] { @ return true; }()) {}",
        "struct S { int b : [] { @ return 3; }(); };",
        "enum E { a = [] { @ return 1; }() };",
        "using T = decltype([] { @ return 0; });",
    ] {
        let a = text.replace('@', USED_MEMBER);
        unknown_pair(&a, &a.replacen("return 1;", "return 2;", 1), "L::k()", NO_ROW);
    }
    // The row around it is unknown itself.
    for text in [
        "auto f() -> decltype([] { @ return 0; }) { return {}; }",
        "template<auto> struct S {}; void f() { S<[] { @ }> s; }",
    ] {
        let a = text.replace('@', USED_MEMBER);
        let b = a.replace("return 1;", "return 2;");
        unknown_pair(&a, &b, "f()", "unknown RefersToUnkeyable(Local)");
    }
}

const DEFAULT_WITH_CLOSURE: &str = "template<class T> auto h(T t) { return sizeof(t); }
    void g(int x = h([a=1]{return a;})) {}";

#[test]
fn unwritten_default_type_changes_the_keyed_specialization_row() {
    let dir = scratch::scratch("default-specialization");
    let read = |file: &str, text: &str| {
        let p = dir.join(file);
        std::fs::write(&p, text).unwrap();
        side(&alone(&p, &["-std=c++23"]), &Map::Identity).unwrap()
    };
    let a = format!("{DEFAULT_WITH_CLOSURE} int f() {{ g(); return 0; }}");
    let one = read("before.cpp", &a);
    let two = read("after.cpp", &a.replace("a=1", "a=1L"));
    for (left, right) in [(&one, &two), (&two, &one)] {
        let c = compare(&left.outcome, &right.outcome);
        // A second, unkeyed diagnostic for h cannot stand in for the
        // specialization itself. Its key must pair the two declarations.
        let mut paired = c.rows.iter().filter(|r| {
            r.before.is_some_and(|d| left.names[&d.index()].starts_with("h<"))
                && r.after.is_some_and(|d| right.names[&d.index()].starts_with("h<"))
        });
        let row = paired.next().expect("paired specialization of h");
        assert!(row.live && paired.next().is_none());
        assert_eq!(verdict_text(row.verdict), "equal");
    }
}

#[test]
fn an_unrelated_row_does_not_inherit_default_types() {
    let text = format!("{DEFAULT_WITH_CLOSURE} int plain(int v) {{ return v; }}");
    rows_are("plain", &["-std=c++23"], &[(&text, &text)], RowVerdict::Equal);
}

fn forced_in_alias(attr: &str) {
    let a = format!(
        "int gv; using T = decltype([] {{
        struct L {{ __attribute__(({attr})) static void k() {{ gv=1; }} }};
        return 0;
    }});"
    );
    unknown_pair(&a, &a.replace("gv=1", "gv=2"), "L::k()", NO_ROW);
}

#[test]
fn a_constructor_in_an_alias_forces_emission() {
    forced_in_alias("constructor");
}

#[test]
fn a_destructor_in_an_alias_forces_emission() {
    forced_in_alias("destructor");
}

#[test]
fn a_numbered_inner_closure_can_have_an_unnumbered_owner() {
    let a = format!("using T = decltype([] {{ return [] {{ {USED_MEMBER} return 0; }}; }});");
    unknown_pair(&a, &a.replace("return 1;", "return 2;"), "L::k()", NO_ROW);
}

#[test]
fn a_numbered_closure_in_a_body_needs_no_extra_diagnostic() {
    let a = format!("inline void f() {{ auto l = [] {{ {USED_MEMBER} return 0; }}; }}");
    let b = a.replace("return 1;", "return 2;");
    let wrong = inline_pair(&a, &b, "identity\nunit different\ndifferent f");
    assert!(wrong.is_empty(), "{wrong}");
}

/// A `used` member of a local class has code when nothing uses the function
/// or variable around it.
#[test]
fn a_forced_local_member_makes_the_row_around_it_live() {
    let started = "struct L { __attribute__((constructor)) static void k() { sink = 1; } };";
    for (text, row) in [
        ("inline void f() { @ }", "f"),
        ("inline void f() { auto l = [] { @ return 0; }; }", "f"),
        ("struct S { void f() { @ } };", "S::f"),
        (
            "template<class T> struct S { void f() { @ } };\
              inline void u() { S<long> s; s.f(); }",
            "S<long>::f",
        ),
        ("inline int v = [] { @ return 0; }();", "v"),
    ] {
        for (member, one, two) in
            [(USED_MEMBER, "return 1;", "return 2;"), (started, "sink = 1;", "sink = 2;")]
        {
            let a = format!("int sink; {}", text.replace('@', member));
            let mut expect = format!("identity\nunit different\ndifferent {row}");
            // An instantiation or a member inside a closure has no fixed place.
            if member == started && (text.starts_with("template") || text.contains("[]")) {
                expect += "\ninit-order unknown \
                           NotCovered(constructor or destructor function not emitted at its definition)";
            }
            let wrong = inline_pair(&a, &a.replace(one, two), &expect);
            assert!(wrong.is_empty(), "{wrong}");
        }
    }
    // The pattern alone emits nothing.
    let a = format!("template<class T> void f() {{ {USED_MEMBER} }}");
    let wrong = inline_pair(&a, &a.replace("return 1;", "return 2;"), "identity\nunit equal");
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_parameter_bound_is_not_a_default_argument() {
    let text = "void g(int (&a)[sizeof([]{ enum E{n=1}; return 0; }())]) {}";
    let wrong = inline_pair(text, text, "identity\nunit equal\nequal g");
    assert!(wrong.is_empty(), "{wrong}");
}

/// The number of errors in the unit `text`, its outcome, and the name of
/// each row's entity.
fn lambda_unit(text: &str) -> (u32, UnitOutcome, Vec<(String, DeclId)>) {
    let dir = scratch::scratch("outcome-lambda");
    let path = dir.join("a.cpp");
    std::fs::write(&path, text).unwrap();
    let (off, error) = ("-Wno-everything", "-Werror=non-pod-varargs");
    let line =
        ["-fsyntax-only", "-std=c++20", off, error, path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
        // The driver returns UnitHasErrors without rows on a diagnostic.
        // Inspect the recovered nodes in the semantic walk itself.
        let outcome = kiln_sema::outcome::unit_outcome(
            fe.ast,
            fe.sm,
            &walker_config_of(fe),
            OutcomeMap::Identity,
        );
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let rows = outcome.rows.values().chain(&outcome.unkeyed);
        let names = rows.map(|r| (name_of(&names, fe.ast, r.decl), r.decl)).collect();
        (outcome, names)
    })
    .unwrap();
    let (outcome, names) = report.value.unwrap();
    (report.errors, outcome, names)
}

/// The number of errors in the unit `text`, and the state of each row.
fn states(text: &str) -> (u32, Vec<(String, RowState)>) {
    let (errors, outcome, names) = lambda_unit(text);
    let rows = outcome.rows.values().chain(&outcome.unkeyed);
    (errors, names.into_iter().zip(rows).map(|((name, _), r)| (name, r.state)).collect())
}

/// The row that holds the body of the one lambda of a unit: that of its
/// call operator, or that of `owner`, which the lambda is in, when a closure
/// is a part of its owner's row.
fn body_row<T: Copy>(rows: &[(String, T)], owner: &str) -> T {
    let of = |is: &dyn Fn(&str) -> bool| {
        let mut found = rows.iter().filter(|(name, _)| is(name));
        let row = found.next().map(|&(_, x)| x);
        assert!(found.next().is_none(), "more than one row for {owner}");
        row
    };
    let row = of(&|n| n.contains(")::operator()")).or_else(|| of(&|n| is_named(n, owner)));
    row.unwrap_or_else(|| panic!("no row holds the lambda of {owner}"))
}

/// The call operators instantiated from one generic lambda share its
/// init-captures with the pattern: a reference to one is no dependent node.
#[test]
fn a_reference_to_an_init_capture_is_no_error_node() {
    let captures = [
        // By value, by reference, two, and a plain one.
        "[m = n](auto x) { return m + x; }(1)",
        "[&m = n](auto x) { m += x; return m; }(1)",
        "[m = n, &k = n](auto x) { return m + k + x; }(1)",
        "[n](auto x) { return n + x; }(1)",
        "[&](auto x) { return n + x; }(1)",
        // Nested: the inner one names its own and the outer one's.
        "[m = n](auto x) { return [k = m, m](auto y) { return k + m + y; }(x); }(1)",
        "[m = n](auto x) { return [&](int y) { return m + y; }(x); }(1)",
        // In an operand that is not evaluated, and in a local variable.
        "[m = n](auto x) { return int(sizeof(m)) + x; }(1)",
        "[m = n](auto x) { static int s = 1; int v = m; return s + v + x; }(1)",
        // Beside the same lambda without `auto`.
        "[m = n](int x) { return m + x; }(1)",
    ];
    let mut units = vec![
        "inline auto l = [m = 3](auto x) { return m + x; }; int g() { return l(1); }".to_owned(),
        "int n; inline auto l = [&m = n](auto x) { return m + x; }; int g() { return l(1); }"
            .to_owned(),
        "inline auto l = [m = 3](auto x) { return [k = m](auto y) { return k + y; }(x); };
         int g() { return l(1); }"
            .to_owned(),
        "template <class... T> int t(T... a) {
           return [...m = a](auto x) { return (m + ... + x); }(1);
         }
         int g() { return t(1, 2); }"
            .to_owned(),
    ];
    for c in captures {
        units.push(format!("inline int f(int n) {{ return {c}; }} int g() {{ return f(1); }}"));
        units.push(format!(
            "template <class T> int t(T n) {{ return {c}; }} int g() {{ return t(1); }}"
        ));
    }
    let mut wrong = String::new();
    for text in &units {
        let (errors, rows) = states(text);
        assert_eq!(errors, 0, "{text}");
        assert!(rows.iter().any(|(name, _)| name == "g()"), "{rows:?}: {text}");
        for (name, state) in rows {
            if state == RowState::Unknown(UnknownReason::ErrorNode) {
                let _ = writeln!(wrong, "{name}\n    {text}");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// A node that is an error keeps the row that holds the call operator's
/// body without a digest, also beside an init-capture. The bodies name no
/// init-capture in an evaluated operand: the reason of such a row can be
/// the capture.
#[test]
fn an_error_beside_an_init_capture_has_no_digest() {
    let state_of = |body: &str| {
        let (errors, rows) = states(&format!(
            "struct S {{}}; int h(int, int);
             inline auto l = [m = 1](auto x, ...) -> int {{ {body} }};
             int g() {{ return l(S()); }}"
        ));
        (errors, body_row(&rows, "l"))
    };
    // The error is a mark on a node that is written as any other: the
    // dependence alone refuses it.
    let va_arg = |ty: &str| {
        format!(
            "__builtin_va_list a; __builtin_va_start(a, x);
             return int(sizeof(m)) + __builtin_va_arg(a, {ty});"
        )
    };
    let (errors, state) = state_of(&va_arg("int"));
    assert_eq!(errors, 0);
    assert!(matches!(state, RowState::Digest(_)), "{state:?}");
    let marked = va_arg("int &");
    // The error is a node of its own.
    let recovered = [
        "return x.no;",
        "x.no(); return 1;",
        "return h(x, 1);",
        "return int(sizeof(m)) + x.no;",
        "return int(sizeof(m + x));",
        "int v = x.no; return int(sizeof(m));",
    ];
    for body in recovered.into_iter().chain([marked.as_str()]) {
        let (errors, state) = state_of(body);
        assert_ne!(errors, 0, "{body}");
        assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode), "{body}");
    }
}

/// A call operator that names its init-capture only in an operand that is
/// not evaluated has a digest, or its owner has, which is compared.
#[test]
fn an_init_capture_in_an_unevaluated_operand_is_compared() {
    let size = |ret: &str| {
        format!(
            "inline int f(int n) {{ return [m = n](auto x) {{ return {ret}; }}(1); }}
             int g() {{ return f(1); }}"
        )
    };
    let throws = |ret: &str| {
        format!(
            "struct V {{ int v() const noexcept; int w() const; }};
             inline int f(V n) {{ return [m = n](auto x) {{ return int({ret}) + x; }}(1); }}
             int g() {{ return f(V()); }}"
        )
    };
    let (plus, minus) = (size("int(sizeof(m)) + x"), size("int(sizeof(m)) - x"));
    let (nothrow, may_throw) = (throws("noexcept(m.v())"), throws("noexcept(m.w())"));
    for (before, after, wanted) in [
        (&plus, &plus, RowVerdict::Equal),
        (&plus, &minus, RowVerdict::Different),
        (&minus, &plus, RowVerdict::Different),
        (&nothrow, &nothrow, RowVerdict::Equal),
        (&nothrow, &may_throw, RowVerdict::Different),
        (&may_throw, &nothrow, RowVerdict::Different),
    ] {
        let ((errors, old, names), (new_errors, new, _)) =
            (lambda_unit(before), lambda_unit(after));
        assert_eq!(errors + new_errors, 0, "\n{before}\n{after}");
        let row = body_row(&names, "f");
        let compared = compare(&old, &new);
        let pair = compared.rows.iter().find(|r| r.before == Some(row)).expect("a compared row");
        assert_eq!(pair.verdict, wanted, "\n{before}\n{after}");
    }
}

#[test]
fn an_instantiated_anonymous_member_uses_its_specialization() {
    let a = "template<class T> struct Box { union { T x; int y; }; };
             int f(Box<int>& x) { return x.x; }";
    let b = a.replace("T x; int y;", "int y; T x;");
    all_are(&[(a, a)], RowVerdict::Equal);
    all_are(&[(a, &b), (&b, a)], RowVerdict::Different);
}

/// The unit verdicts of `cases` in both orders that are not among
/// `allowed`.
fn units_beside(allowed: &[&str], args: &[&str], cases: &[(&str, &str)]) -> String {
    let dir = scratch::scratch("outcome-units");
    let line = [&["-Wno-everything"], args].concat();
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        side(&alone(&p, &line), &Map::Identity).unwrap().outcome
    };
    let mut wrong = String::new();
    for (before, after) in cases {
        let (b, a) = (write("before.cpp", before), write("after.cpp", after));
        for c in [compare(&b, &a), compare(&a, &b)] {
            let unit = match c.unit {
                UnitVerdict::Equal => "equal",
                UnitVerdict::EqualInCore => "equal-in-core",
                UnitVerdict::Unknown(_) if only_order_differs(&c) => "order",
                UnitVerdict::Unknown(_) => "unknown",
                UnitVerdict::Different => "different",
            };
            if !allowed.contains(&unit) {
                let _ = writeln!(wrong, "{unit} {args:?}\n    {before}\n    {after}");
            }
        }
    }
    wrong
}

/// Whether the sequences of the declarations are all that differs: the items
/// of the unit are equal, and so is every live row.
fn only_order_differs(c: &Comparison) -> bool {
    let changed = UnknownReason::NotCovered(Uncovered::Fact("order of declarations changed"));
    matches!(c.unit, UnitVerdict::Unknown(Some((_, r))) if r == changed)
        && c.rows.iter().all(|r| !r.live || r.verdict == RowVerdict::Equal)
}

/// The units are unknown for the order of their declarations alone.
fn equal_but_for_order(cases: &[(&str, &str)]) {
    let wrong = units_beside(&["order"], &[], cases);
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Code generation emits something else for the two units.
fn never_equal(args: &[&str], cases: &[(&str, &str)]) {
    let wrong = units_beside(&["unknown", "order", "different"], args, cases);
    assert!(wrong.is_empty(), "\n{wrong}");
}

fn units_equal(args: &[&str], cases: &[(&str, &str)]) {
    let wrong = units_beside(&["equal"], args, cases);
    assert!(wrong.is_empty(), "\n{wrong}");
}

const X86: &str = "--target=x86_64-unknown-linux-gnu";

/// A variable is emitted when a declaration of it is a definition, with an
/// initializer or without.
#[test]
fn a_variable_without_an_initializer_has_a_row() {
    let mut wrong = String::new();
    for (before, after, expect) in [
        (
            "void g() { extern int v; }",
            "void g() { extern int v; } int v;",
            "unit different\nequal f\nequal g\nadded g()::v",
        ),
        ("", "int v;", "unit different\nequal f\nadded v"),
        ("int v;", "long v;", "unit different\nequal f\ndifferent v"),
        ("char buf[4096];", "char buf[8];", "unit different\nequal f\ndifferent buf"),
        (
            "template<class T> T v;",
            "template<class T> T v; template int v<int>;",
            "unit different\nequal f\nadded v<int>",
        ),
        (
            "__attribute__((section(\"set\"), used)) int a;",
            "__attribute__((section(\"set\"), used)) int a; __attribute__((section(\"set\"), used)) int b;",
            "unit different\nequal f\nequal a\nadded b",
        ),
    ] {
        let unit = |text: &str| format!("{text}\nint f() {{ return 0; }}");
        wrong += &inline_pair(&unit(before), &unit(after), expect);
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    never_equal(
        &[],
        &[
            ("", "thread_local int v;"),
            ("", "__attribute__((weak)) int v;"),
            ("", "alignas(64) int v;"),
            ("", "namespace n { int v; }"),
            ("", "extern \"C\" { int v; }"),
            ("", "extern int v = 1;"),
            ("", "extern const int v; const int v = 1;"),
            ("", "__attribute__((used)) inline int v;"),
            ("", "__attribute__((used)) static int v;"),
            ("", "template<class T> T v; template<> int v<int>;"),
            ("struct S { static int v; };", "struct S { static int v; }; int S::v;"),
            ("int v;", "int v; extern __attribute__((visibility(\"hidden\"))) int v;"),
            ("extern \"C\" int f() { return 1; }", "extern \"C\" { int f() { return 1; } int v; }"),
        ],
    );
    // These define nothing.
    equal_but_for_order(&[("int f() { return 1; }", "extern int v; int f() { return 1; }")]);
    units_equal(&[], &[("int f() { return 1; }", "template<class T> T v; int f() { return 1; }")]);
}

/// A use has the code model of the declaration that it names, so one that
/// only a later declaration has is not in the row. The IR says that it counts.
#[test]
fn a_code_model_of_a_later_declaration_is_unknown() {
    const LARGE: &str = "__attribute__((model(\"large\")))";
    let dir = scratch::scratch("outcome-code-model");
    let run = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        let input = alone(&p, &[X86]);
        (side(&input, &Map::Identity).unwrap().outcome, ir_of(&input).unwrap())
    };
    for last in ["extern MODEL int x;", "MODEL int x = 1;"] {
        let unit = |first: &str, later: &str| {
            let last = last.replace("MODEL", later);
            format!("extern {first} int x; int g() {{ return x; }} {last}")
        };
        let (one, in_one) = run("before.cpp", &unit(LARGE, ""));
        let (two, in_two) = run("after.cpp", &unit("", LARGE));
        assert_ne!(ir_difference(&in_one, &in_two, &Map::Identity), "", "{last}");
        assert_eq!(one.order.sequence, two.order.sequence, "{last}");
        assert_eq!(compare(&one, &one).unit, UnitVerdict::Equal, "{last}");
        for c in [compare(&one, &two), compare(&two, &one), compare(&two, &two)] {
            assert!(matches!(c.unit, UnitVerdict::Unknown(_)), "{last}: {c:?}");
        }
    }
}

/// What code generation emits without a body or a `}`.
#[test]
fn what_is_emitted_without_a_definition_has_a_row() {
    never_equal(
        &[X86],
        &[
            ("", "__attribute__((cpu_dispatch(ivybridge, atom))) void d(void);"),
            (
                "__attribute__((cpu_dispatch(ivybridge, atom))) void d(void);",
                "__attribute__((cpu_dispatch(generic, atom))) void d(void);",
            ),
            (
                "extern \"C\" int f() { return 1; } extern \"C\" int g();",
                "extern \"C\" int f() { return 1; } extern \"C\" int g() __attribute__((alias(\"f\")));",
            ),
            (
                "extern \"C\" void *f() { return 0; } extern \"C\" int g();",
                "extern \"C\" void *f() { return 0; } extern \"C\" int g() __attribute__((ifunc(\"f\")));",
            ),
        ],
    );
    // An enumeration with a fixed type is complete where it is declared.
    never_equal(
        &[],
        &[
            ("enum E : int; void f(E) {}", "enum E : long; void f(E) {}"),
            ("enum class E; void f(E) {}", "enum class E : char; void f(E) {}"),
            (
                "enum E : int; int f(E *p) { return *p; }",
                "enum __attribute__((may_alias)) E : int; int f(E *p) { return *p; }",
            ),
        ],
    );
}

/// Code generation reads some facts of a function from another declaration
/// than its definition, or from any of them.
#[test]
fn a_fact_of_another_declaration_changes_the_row() {
    let later = |a: &str| format!("int f(int *p) {{ return *p; }} {a} int f(int *p);");
    let first = |a: &str| format!("{a} int f(int *p); int f(int *p) {{ return *p; }}");
    let attr = |a: &str| format!("__attribute__(({a}))");
    for a in ["cold", "section(\"x\")", "visibility(\"hidden\")", "weak", "used", "target(\"avx\")"]
    {
        never_equal(&[X86], &[(&first(""), &first(&attr(a)))]);
    }
    // It makes another version of the function.
    never_equal(&[X86], &[(&later(""), &later(&attr("target(\"avx\")")))]);
    // Sema drops these after the definition.
    for a in ["cold", "section(\"x\")", "visibility(\"hidden\")", "weak", "used"] {
        units_equal(&[X86], &[(&later(""), &later(&attr(a)))]);
    }
    never_equal(
        &[],
        &[
            // The label.
            ("int f() { return 1; }", "int f() asm(\"x\"); int f() { return 1; }"),
            // The linkage.
            ("int f() { return 1; }", "extern \"C\" int f(); int f() { return 1; }"),
            ("int f() { return 1; }", "static int f(); int f() { return 1; }"),
            ("int f() { return 1; }", "inline int f(); int f() { return 1; }"),
            // The exception specification.
            ("int f() { return 1; }", "int f() noexcept; int f() noexcept { return 1; }"),
            // `maybe_undef` counts on the declaration that a call names.
            (
                "void m(int x); void m(int x); void g(int a) { m(a); }",
                "void m(int x __attribute__((maybe_undef))); void m(int x); void g(int a) { m(a); }",
            ),
            (
                "void m(int x) {} void m(int x); void g(int a) { m(a); }",
                "void m(int x) {} void m(int x __attribute__((maybe_undef))); void g(int a) { m(a); }",
            ),
            (
                "void m(int x) {} void g(int a) { m(a); } void m(int x __attribute__((maybe_undef)));",
                "void m(int x) {} void m(int x __attribute__((maybe_undef))); void g(int a) { m(a); }",
            ),
        ],
    );
    // The first declaration of a system header can say more than the
    // definition, and the symbol has the argument of its attribute.
    let header = |spec: &str| {
        format!(
            "# 1 \"h.h\" 1 3\nextern \"C\" int f(int) {spec};\n# 2 \"a.cpp\" 2\nvoid x(); extern \"C\" int f(int a) {{ x(); return a; }}"
        )
    };
    rows_are("f", &[], &[(&header(""), &header("noexcept"))], RowVerdict::Different);
    let sized = |n: &str| {
        let p = |n: &str| format!("int m(void *const p __attribute__((pass_object_size({n}))))");
        format!("{}; {} {{ return 1; }}", p(n), p("0"))
    };
    never_equal(&[], &[(&sized("0"), &sized("1"))]);
    // The pattern gets the attribute after the function was instantiated.
    let pattern = |a: &str| {
        format!(
            "template<class T> int f(T x); int g() {{ return f(1); }} template<class T> {a} int f(T x) {{ return x; }}"
        )
    };
    units_equal(&[X86], &[(&pattern(""), &pattern("[[maybe_unused]]"))]);
    for a in ["used", "retain", "returns_twice"] {
        rows_are("f<int>", &[X86], &[(&pattern(""), &pattern(&attr(a)))], RowVerdict::Different);
    }
    for a in ["weak", "visibility(\"hidden\")"] {
        never_equal(&[X86], &[(&pattern(""), &pattern(&attr(a)))]);
    }
    // A call passes the size that the attribute's argument asks for.
    let size = |n: &str| {
        format!(
            "int m(void *const p __attribute__((pass_object_size({n})))); int f() {{ char b[4]; return m(b); }}"
        )
    };
    rows_are("f", &[], &[(&size("0"), &size("1"))], RowVerdict::Different);
    let dynamic = size("0").replace("pass_object_size", "pass_dynamic_object_size");
    rows_are("f", &[], &[(&size("0"), &dynamic)], RowVerdict::Different);
    let contract = (
        "int f(int a); int f(int a) { return a; }",
        "int f(int a) pre(a > 0); int f(int a) { return a; }",
    );
    never_equal(&["-std=c++26", "-fcontracts"], &[contract]);
    // `inline` on any declaration makes a constexpr function's hint.
    rows_are(
        "f",
        &[],
        &[(
            "constexpr int f(); constexpr int f() { return 1; } auto address() { return &f; }",
            "inline constexpr int f(); constexpr int f() { return 1; } auto address() { return &f; }",
        )],
        RowVerdict::Different,
    );
    // Visibility that is written stays under `-fvisibility=hidden`.
    let shown = "__attribute__((visibility(\"default\")))";
    never_equal(
        &["-fvisibility=hidden"],
        &[
            ("int f() { return 1; }", &format!("{shown} int f(); int f() {{ return 1; }}")),
            (
                "namespace n { int f() { return 1; } }",
                &format!("namespace n {shown} {{ int f() {{ return 1; }} }}"),
            ),
        ],
    );
}

#[test]
fn a_declaration_that_adds_no_fact_changes_no_row() {
    equal_but_for_order(&[
        ("int f(int x) { return x; }", "int f(int); int f(int x) { return x; }"),
        ("int f(int x) { return x; }", "extern int f(int); int f(int x) { return x; }"),
        (
            "inline int f(int x) { return x; }",
            "inline int f(int); inline int f(int x) { return x; }",
        ),
        ("inline int f(int x) { return x; }", "inline int f(int); int f(int x) { return x; }"),
        (
            "constexpr int f(int x) { return x; }",
            "constexpr int f(int); constexpr int f(int x) { return x; }",
        ),
        (
            "__attribute__((cold)) int f(int x) { return x; }",
            "__attribute__((cold)) int f(int); int f(int x) { return x; }",
        ),
        (
            "namespace n { int f(int x) { return x; } }",
            "namespace n { int f(int); } int n::f(int x) { return x; }",
        ),
    ]);
}

/// The symbol of a function holds facts that its key does not.
#[test]
fn a_fact_of_the_linkage_name_alone_changes_the_row() {
    let tag = "__attribute__((abi_tag(\"t\")))";
    let tagged = |text: &str| (text.replace('@', ""), text.replace('@', tag));
    for text in [
        "struct @ S; void f(S *) {}",
        "struct @ S; S *f() { return 0; }",
        "enum @ E : int; void f(E) {}",
        "template<class T> struct @ S; void f(S<int> *) {}",
        "template<class> struct @ X; template<template<class> class> struct Y; void f(Y<X> *) {}",
        "inline namespace n @ { struct S; } S *f() { return 0; }",
        "extern int v @; template<int *> void f() {} void g() { f<&v>(); }",
    ] {
        let (before, after) = tagged(text);
        never_equal(&[], &[(&before, &after)]);
    }
    let pointer = |spec: &str| {
        format!("template<class T> void f(void (*)() {spec}) {{}} void g() {{ f<int>(0); }}")
    };
    let boxed = |spec: &str| {
        format!(
            "template<class T> struct Box; template<class T> void f(Box<void() {spec}> *) {{}} void g() {{ f<int>(0); }}"
        )
    };
    let (zero, one) = ("noexcept(sizeof(T) > 0)", "noexcept(sizeof(T) > 1)");
    never_equal(
        &["-std=c++11"],
        &[
            (&pointer(one), &pointer(zero)),
            (&pointer(""), &pointer("throw(T)")),
            (&boxed(""), &boxed(zero)),
        ],
    );
}

/// A caller is `nounwind` when its callees are known not to throw, which a
/// body says once it is emitted; start-up functions run in order.
#[test]
fn the_order_of_emission_changes_the_unit() {
    let t = "template<class T> int t(T) { return 1; }";
    let chain = "inline int h() { return 1; } inline int n() noexcept { return h(); }";
    let with = |base: &str, more: &str| format!("{base} {more}");
    let listed = |a: &str| {
        let f = |name: &str| format!("__attribute__(({a})) void {name}() {{}}");
        (with(&f("a"), &f("b")), with(&f("b"), &f("a")))
    };
    never_equal(
        &[],
        &[
            (
                "int f() { return 1; } int u() { return f(); }",
                "int f(); int u() { return f(); } int f() { return 1; }",
            ),
            (
                "namespace n { int f() { return 1; } } int u() { return n::f(); }",
                "namespace n { int f(); } int u() { return n::f(); } int n::f() { return 1; }",
            ),
            (
                &with(chain, "int a() { return n(); } int b() { return h(); }"),
                &with(chain, "int b() { return h(); } int a() { return n(); }"),
            ),
            (
                &with(t, "template int t<int>(int); int a() { return t(1); }"),
                &with(t, "int a() { return t(1); } template int t<int>(int);"),
            ),
            (
                &with(t, "template<> int t<int>(int) { return 2; } int a() { return t(1); }"),
                &with(
                    t,
                    "template<> int t<int>(int); int a() { return t(1); } template<> int t<int>(int) { return 2; }",
                ),
            ),
            (
                "template<class T> __attribute__((used)) void t(T) {} void a() { t(1); } void b() { t(1L); }",
                "template<class T> __attribute__((used)) void t(T) {} void b() { t(1L); } void a() { t(1); }",
            ),
        ],
    );
    for a in ["constructor", "destructor", "constructor(200)"] {
        let (before, after) = listed(a);
        let wrong =
            inline_pair(&before, &after, "unit unknown\ninit-order different\nequal a\nequal b");
        assert!(wrong.is_empty(), "{wrong}");
        units_equal(&[], &[(&before, &before), (&after, &after)]);
    }
    for a in ["used", "used, retain"] {
        let (before, after) = listed(a);
        never_equal(&[], &[(&before, &after)]);
        units_equal(&[], &[(&before, &before), (&after, &after)]);
    }
    // Nothing depends on the order of these, and that is not known.
    equal_but_for_order(&[
        (
            "int a() { return 1; } int b() { return 2; }",
            "int b() { return 2; } int a() { return 1; }",
        ),
        (
            "int g() { return 1; } int a() { return g(); } int b() { return g(); }",
            "int g() { return 1; } int b() { return g(); } int a() { return g(); }",
        ),
        (
            "int f() noexcept { return 1; } int u() { return f(); }",
            "int f() noexcept; int u() { return f(); } int f() noexcept { return 1; }",
        ),
        (
            &with(t, "int a() { return t(1); } int b() { return t(1); }"),
            &with(t, "int b() { return t(1); } int a() { return t(1); }"),
        ),
    ]);
}

/// Changing a dependent argument removes and adds a row under the same
/// printed name. The pair directory format gives one verdict per name.
#[test]
fn the_sequence_template_element_type_and_bound_are_part_of_the_key() {
    let dir = scratch::scratch("sequence-keys");
    let source = "template<class T, T...> struct Seq {};
                  template<class T, T...> struct Other {};
                  template<int N> __make_integer_seq<Seq, int, N> pick() { return {}; }
                  int main() { (void)pick<2>(); (void)pick<3>(); }";
    let packs = "template<class T, T...> struct Seq {};
                 template<class...> struct List {};
                 template<class... Ts, class... Us>
                 __make_integer_seq<Seq, int, sizeof...(Ts)> pick(List<Ts...>, List<Us...>) {
                     return {};
                 }
                 int main() { (void)pick(List<int>{}, List<char>{}); }";
    let path = dir.join("test.cpp");
    let run = |args: &[&str]| {
        let read = |text: &str| {
            std::fs::write(&path, text).unwrap();
            side(&alone(&path, args), &Map::Identity).unwrap()
        };
        let key = |s: &Side, name: &str| {
            s.outcome
                .rows
                .iter()
                .find_map(|(&key, row)| (s.names[&row.decl.index()] == name).then_some(key))
                .unwrap_or_else(|| panic!("missing {name} in {:?}", s.names))
        };
        let check = |before: &Side, after: Side, name: &str| {
            assert_ne!(key(before, name), key(&after, name), "{args:?}");
            let c = compare(&before.outcome, &after.outcome);
            assert_eq!(c.unit, UnitVerdict::Different, "{args:?}");
            let found = rows(&c, before, &after, false);
            for verdict in ["removed", "added"] {
                assert!(
                    found.iter().any(|(n, v, live)| *live && n == name && v == verdict),
                    "{args:?} {found:?}"
                );
            }
        };
        let original = read(source);
        assert_ne!(key(&original, "pick<2>()"), key(&original, "pick<3>()"));
        for replacement in ["Seq, int, N + 1", "Seq, long, N", "Other, int, N"] {
            check(&original, read(&source.replace("Seq, int, N", replacement)), "pick<2>()");
        }
        // Equal lengths give the same result type. The signature
        // still distinguishes which pack supplied the bound.
        check(
            &read(packs),
            read(&packs.replace("...(Ts)", "...(Us)")),
            "pick<int, char>(List<int>, List<char>)",
        );
    };
    for target in TARGETS {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for std in ["-std=c++17", "-std=gnu++23"] {
                run(&[target, level, std]);
                run(&[target, level, std, TABLE]);
            }
        }
    }
}

/// A specialization that is written with a pack names another spelling of
/// itself.
#[test]
fn a_specialization_written_with_a_pack_has_its_facts() {
    let ints = |of: &str, ns: &str| {
        format!(
            "template <class T, T... I> struct Seq {{ }};
             template <class... T> using For = __make_integer_seq<Seq, {of}, sizeof...(T)>;
             namespace {ns} {{ template <class... T> int g() {{ return For<T...>(), 7; }} }}
             int main() {{ return {ns}::g<int>() - 7; }}"
        )
    };
    let same =
        "unit equal\nequal legacy::g<int>\nequal main\nequal Seq<int, 0>\nequal Seq<int, 0>::Seq";
    let mut wrong = inline_pair(&ints("int", "legacy"), &ints("int", "legacy"), same);
    wrong += &inline_pair(
        &ints("int", "legacy"),
        &ints("int", "acme"),
        &format!("move legacy -> acme: g\n{same}"),
    );
    assert!(wrong.is_empty(), "\n{wrong}");
    rows_are(
        "legacy::g<int>",
        &[],
        &[(&ints("int", "legacy"), &ints("long", "legacy"))],
        RowVerdict::Different,
    );
    // The constructor that `std::pair` has for `std::piecewise_construct`.
    let pair = |arg: &str| {
        format!(
            "template<class... A> struct Tup {{}}; struct P {{ int v; template<class... A, class... B> P(int, Tup<A...>, Tup<B...>) : v(1) {{}} }};
             typedef int I __attribute__((aligned(64))); int f(I *p) {{ P q(1, Tup<{arg} &&>(), Tup<>()); return q.v; }}"
        )
    };
    rows_are("f", &[], &[(&pair("int"), &pair("int"))], RowVerdict::Equal);
    rows_are("f", &[], &[(&pair("int"), &pair("long"))], RowVerdict::Different);
}

#[test]
fn a_pair_can_expect_a_destination_collision_by_variant_name() {
    let dir = scratch::scratch("outcome-refused-name");
    let text = "namespace old { int x; } namespace app { int x; }";
    write_pair(&dir, &[("before.cpp", text), ("after.cpp", text)]);
    let e = parse_expect("move old -> app: x\nunit refused DestinationCollision", false);
    assert_eq!(pair(&dir, &e).unwrap(), "");
}

#[test]
fn an_explicit_stay_can_name_the_friends_of_two_classes() {
    let dir = scratch::scratch("outcome-friend-stays");
    let path = dir.join("test.cpp");
    std::fs::write(
        &path,
        "namespace old {
        struct S { friend int get(S) { return 1; } };
        struct T { friend int get(T) { return 2; } };
    }",
    )
    .unwrap();
    let e = parse_expect("move old -> app\nstay get\nunit different", false);
    let projected = side(&alone(&path, &[]), &e.map).unwrap();
    let rename = parse_expect("rename old -> app\nunit unknown", false);
    let all = side(&alone(&path, &[]), &rename.map).unwrap();
    let c = compare(&projected.outcome, &all.outcome);
    assert_eq!(c.rows.iter().filter(|r| r.verdict == RowVerdict::Removed).count(), 2);
    assert_eq!(c.rows.iter().filter(|r| r.verdict == RowVerdict::Added).count(), 2);
}

#[test]
fn alias_guides_in_a_namespace_move() {
    let dir = scratch::scratch("outcome-alias-guides");
    let path = dir.join("test.cpp");
    let text = "namespace lib { template<class T> struct W { W(T); }; }
              namespace old { template<class T> using Al=lib::W<T>;
              int g() { Al a(1); return 0; } }";
    std::fs::write(&path, text).unwrap();
    let input = alone(&path, &["-std=c++23"]);
    let select = |entry: &str| {
        let e = parse_expect(&format!("move old -> app{entry}\nunit unknown"), false);
        side(&input, &e.map).unwrap().outcome
    };
    assert_eq!(select(": Al, g"), select(""));
}

const TARGETS: [&str; 2] =
    ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"];

/// The row of `f` in both orders and for both targets.
fn block_unions_are(cases: &[(&str, &str)], wanted: RowVerdict) {
    for target in TARGETS {
        for (a, b) in cases {
            rows_are("f", &[target], &[(a, b), (b, a)], wanted);
        }
    }
}

/// The union is defined in the row of its function, and a use of a member is
/// the object and the member's position.
#[test]
fn an_anonymous_union_of_a_body_is_in_the_row_of_its_function() {
    let cases = [
        "int f() { union { int i; char c; }; i = 7; return i; }",
        "int f() { static union { int i; char c; }; return i++; }",
        "int f() { union { int i = 5; char c; }; return i; }",
        "int f() { union { struct { int a; int b; }; long l; }; a = 1; b = 2; return a; }",
        "int f() { union { struct { int a; } s; long l; }; s.a = 1; return s.a; }",
        "int f() { static union { int i; char c; }; i = 1; return [] { return i; }(); }",
        "int f() { union { int i; char c; }; i = 1; return [x = i] { return x; }(); }",
        "int f() { struct L { int m() { union { int i; char c; }; i = 2; return i; } };
                   L l; return l.m(); }",
        "struct P { int x; }; int f() { union { int i; P p[2]; }; p[1].x = 1; return i; }",
    ];
    block_unions_are(&cases.map(|c| (c, c)), RowVerdict::Equal);
    for c in cases {
        units_are(&[(c, c)], UnitVerdict::Equal);
    }
}

/// Only the definition of the union changes, or which member a use names.
#[test]
fn a_changed_anonymous_union_of_a_body_changes_the_row() {
    let base = "int f() { union { int i; char c; }; i = 7; return i; }";
    let changed = [
        "int f() { union { char c; int i; }; i = 7; return i; }",
        "int f() { union { long i; char c; }; i = 7; return i; }",
        "int f() { union { int i; short c; }; i = 7; return i; }",
        "int f() { union { int i; char c; char d[32]; }; i = 7; return i; }",
        "int f() { union { int i; char c; long double d; }; i = 7; return i; }",
        "int f() { union { int i; alignas(16) char c; }; i = 7; return i; }",
        "int f() { union alignas(16) { int i; char c; }; i = 7; return i; }",
        "int f() { union { int i; char c; } __attribute__((packed)); i = 7; return i; }",
        "int f() { union { int i : 9; char c; }; i = 7; return i; }",
        "int f() { union { volatile int i; char c; }; i = 7; return i; }",
        "int f() { union { int i = 1; char c; }; i = 7; return i; }",
        "int f() { static union { int i; char c; }; i = 7; return i; }",
        "int f() { struct { int i; char c; } u; u.i = 7; return u.i; }",
        "int f() { union { int i; char c; } u; u.i = 7; return u.i; }",
        "int f() { union { int j; char c; }; int i; i = 7; return i; }",
        "int f() { union { int i; char c; }; int j; j = 7; return j; }",
        "int f() { union { int x; char y; }; union { int i; char c; }; i = 7; return i; }",
        "int f() { union { int i; char c; }; union { int x; char y; }; i = 7; return i; }",
    ];
    block_unions_are(&changed.map(|c| (base, c)), RowVerdict::Different);
    let cases = [
        // The read names the other member after the write.
        (
            "int f() { union { int i; int j; }; i = 7; return j; }",
            "int f() { union { int j; int i; }; i = 7; return j; }",
        ),
        (
            "int f() { union { int i; int j; }; i = 7; return i; }",
            "int f() { union { int i; int j; }; i = 7; return j; }",
        ),
        // The same names and positions, in the other of two unions.
        (
            "int f() { union { int a; char c; }; union { int b; char d; }; a = 1; b = 2; return a; }",
            "int f() { union { int a; char c; }; union { int b; char d; }; a = 1; b = 2; return b; }",
        ),
        (
            "int f() { union { int a; long c; }; union { int b; char d; }; a = 1; b = 2; return a; }",
            "int f() { union { int b; char d; }; union { int a; long c; }; a = 1; b = 2; return a; }",
        ),
        (
            "int f() { union { int i; }; i = 1; { union { int i; }; i = 2; return i; } }",
            "int f() { union { int i; }; i = 1; { union { int j; }; i = 2; return i; } }",
        ),
        (
            "int f() { union { int i = 5; char c; }; return i; }",
            "int f() { union { int i = 6; char c; }; return i; }",
        ),
        // Below the union.
        (
            "int f() { union { struct { int a; int b; }; long l; }; a = b = 1; return a; }",
            "int f() { union { struct { int b; int a; }; long l; }; a = b = 1; return a; }",
        ),
        (
            "int f() { union { struct { int a; } s; long l; }; s.a = 1; return s.a; }",
            "int f() { union { struct { int a; int b; } s; long l; }; s.a = 1; return s.a; }",
        ),
        (
            "int f() { static union { int i = 5; char c; }; return i; }",
            "int f() { static union { int i = 6; char c; }; return i; }",
        ),
    ];
    block_unions_are(&cases, RowVerdict::Different);
}

/// The union of an instantiated body belongs to the specialization, also
/// after a branch that is discarded in one of them.
#[test]
fn an_anonymous_union_of_an_instantiated_body_belongs_to_the_specialization() {
    let a = "template<class T> int k(T x) {
                 if constexpr (sizeof(T) == 8) { union { char q; T z; }; z = x; return z; }
                 union { T a; char c; }; a = x; return a; }
             int f() { return k(3) + k(4L); }";
    let first = a.replace("char q; T z;", "T z; char q;");
    let second = a.replace("T a; char c;", "char c; T a;");
    // Only the specialization for `long` keeps the first union.
    let (equal, different) = (RowVerdict::Equal, RowVerdict::Different);
    for (b, of_int, of_long) in
        [(a, equal, equal), (&*first, equal, different), (&*second, different, different)]
    {
        for target in TARGETS {
            for pair in [(a, b), (b, a)] {
                assert_eq!(row_verdicts("k<int>", &[target], &[pair]), [of_int], "{b}");
                assert_eq!(row_verdicts("k<long>", &[target], &[pair]), [of_long], "{b}");
            }
        }
    }
}

/// What the row of an anonymous union in a body does not cover has a reason.
#[test]
fn an_anonymous_union_of_a_body_that_is_not_covered_is_unknown() {
    const TRIVIAL: &str = "unknown NotCovered(anonymous union with a member that is not trivial)";
    let of = |class: &str, member: &str| {
        format!("{class} int f() {{ union {{ int i; {member} }}; i = 1; return i; }}")
    };
    let cases = [
        (of("struct M { M(); int x; };", "M m;"), TRIVIAL),
        (of("struct M { ~M(); int x; };", "M m;"), TRIVIAL),
        (of("struct M { M() = default; M(int); int x; };", "M m;"), TRIVIAL),
        (of("struct M { M() = default; M(const M&); int x; };", "M m;"), TRIVIAL),
        (of("struct M { M() = default; M(M&&); int x; };", "M m;"), TRIVIAL),
        (of("struct N { ~N(); }; struct M { N n; };", "M m;"), TRIVIAL),
        (of("struct M { ~M(); int x; };", "M m[2][3];"), TRIVIAL),
        (of("struct M { ~M(); int x; };", "struct { M m; };"), TRIVIAL),
        (of("struct M { int x; };", "M m;"), "equal"),
        (of("struct M { ~M(); int x; };", "M *m;"), "equal"),
        // The operand is not evaluated, so nothing writes the union.
        (
            "unsigned long f() { return sizeof(({ union { int i; char c; }; i = 1; i; })); }"
                .to_owned(),
            "unknown NotCovered(unwritten block-scope definition)",
        ),
        // Another row would name the member of the static object.
        (
            "template<int *P> int h() { return *P; }
             int f() { static union { int i; char c; }; return h<&i>(); }"
                .to_owned(),
            "unknown RefersToUnkeyable(Local)",
        ),
    ];
    for (text, wanted) in &cases {
        for target in TARGETS {
            let v = row_verdicts("f", &["-std=c++26", target], &[(text, text)]);
            assert_eq!(verdict_text(v[0]), *wanted, "{text}");
        }
    }
}

/// Each copy of the body of `template for` has a union of its own.
#[test]
fn an_anonymous_union_of_an_expanded_body_belongs_to_its_copy() {
    let a = "int f() { int s = 0; template for (constexpr int v : {1, 2}) {
                 union { char q[v]; short i; }; i = v; s = s + sizeof(q) + i; } return s; }";
    let rest = "union { char q[v]; long i; };";
    let changed = [
        a.replace("char q[v]; short i;", "short i; char q[v];"),
        a.replace("short i;", "long i;"),
        a.replace("q[v]", "q[3 - v]"),
        a.replace("i = v;", &format!("{{ {rest} }} i = v;")),
    ];
    for target in TARGETS {
        let args = ["-std=c++26", target];
        rows_are("f", &args, &[(a, a)], RowVerdict::Equal);
        for b in &changed {
            rows_are("f", &args, &[(a, b), (b, a)], RowVerdict::Different);
        }
    }
}

/// A capture of a member is an error, and the function has no digest.
#[test]
fn a_captured_member_of_an_anonymous_union_is_an_error() {
    let dir = scratch::scratch("outcome-union-capture");
    let path = dir.join("a.cpp");
    let line = ["-fsyntax-only", "-std=c++20", "-Wno-everything", path.to_str().unwrap()]
        .map(str::to_owned);
    for lambda in ["[i] { return i; }", "[&] { return i; }", "[=] { return i; }"] {
        let text = format!("int f() {{ union {{ int i; char c; }}; i = 1; return {lambda}(); }}");
        std::fs::write(&path, text).unwrap();
        // Unlike `states`, ask the driver what it returns for a unit with errors.
        let report = run_front_end("kiln++", &line, FrontEndOptions::default(), |fe| {
            unit_outcome(fe, OutcomeMap::Identity)
        })
        .unwrap();
        assert_ne!(report.errors, 0, "{lambda}");
        let outcome = report.value.unwrap();
        assert_eq!(outcome.unknown, Some(UnknownReason::UnitHasErrors), "{lambda}");
        assert!(outcome.rows.is_empty() && outcome.unkeyed.is_empty(), "{lambda}");
    }
}

/// What makes code generation emit an inline function, other than the body
/// of another function: a user of each kind, with what is written before it.
const USERS: &[(&str, &str, &[&str])] = &[
    ("variable", "", &["int x = f();"]),
    ("static variable", "", &["static int x = f();"]),
    ("array", "", &["int x[2] = {f(), 1};"]),
    ("static data member", "struct S { static int x; };", &["int S::x = f();"]),
    ("inline static data member", "", &["struct S { static inline int x = f(); };"]),
    ("inline variable", "", &["inline int x = f();"]),
    ("thread-local variable", "", &["thread_local int x = f();"]),
    ("inline thread-local variable", "", &["inline thread_local int x = f();"]),
    ("address", "", &["int (*p)() = f;"]),
    ("address in an inline variable", "inline int (*p)() = f;", &["auto a() { return p; }"]),
    ("address in a static variable", "static int (*p)() = f;", &["auto a() { return p; }"]),
    ("variable template", "template<class T> T v = f();", &["int a() { return v<int>; }"]),
    (
        "explicit instantiation of a variable",
        "template<class T> T v = f();",
        &["template int v<int>;"],
    ),
    (
        "explicit specialization of a variable",
        "template<class T> T v = 1;",
        &["template<> int v<int> = f();"],
    ),
    (
        "member of a template",
        "template<class T> struct S { static T x; }; template<class T> T S<T>::x = f();",
        &["int a() { return S<int>::x; }"],
    ),
    (
        "explicit instantiation of a member",
        "template<class T> struct S { static T x; }; template<class T> T S<T>::x = f();",
        &["template int S<int>::x;"],
    ),
    ("destructor", "struct D { ~D() { f(); } };", &["D d;"]),
    ("destructor of an array", "struct D { ~D() { f(); } };", &["D d[2];"]),
    ("destructor of a member", "struct D { ~D() { f(); } }; struct E { D d; };", &["E d;"]),
    ("destructor of a local variable", "struct D { ~D() { f(); } };", &["void a() { D d; }"]),
    (
        "destructor of a temporary",
        "struct D { ~D() { f(); } }; struct E { D d; };",
        &["void a() { E{}; }"],
    ),
    (
        "destructor of a parameter",
        "struct D { ~D() { f(); } }; struct E { D d; }; void t(E);",
        &["void a() { t({}); }"],
    ),
    ("destructor of a thrown object", "struct D { ~D() { f(); } };", &["void a() { throw D(); }"]),
    (
        "destructor in delete",
        "struct D { ~D() { f(); } }; struct E { D d; };",
        &["void a(E* e) { delete e; }"],
    ),
    (
        "destructor of a static local variable",
        "struct D { ~D() { f(); } };",
        &["void a() { static D d; }"],
    ),
    ("constructor", "struct C { C() { f(); } };", &["C c;"]),
    (
        "inherited constructor",
        "struct B { B(int) { f(); } }; struct C : B { using B::B; };",
        &["C c(1);"],
    ),
    ("vtable", "struct V { virtual int v() { return f(); } };", &["V x;"]),
    (
        "vtable of a local variable",
        "struct V { virtual int v() { return f(); } };",
        &["void a() { V x; }"],
    ),
    (
        "vtable of a base",
        "struct V { virtual int v() { return f(); } }; struct W : V {};",
        &["void a() { W x; }"],
    ),
    (
        "vtable with a key function",
        "struct V { virtual void k(); virtual int v() { return f(); } };",
        &["void V::k() {}"],
    ),
    (
        "vtable of a template",
        "template<class T> struct V { virtual T v() { return f(); } };",
        &["template struct V<int>;"],
    ),
    (
        "two key functions",
        "struct V { virtual void k(); virtual int v() { return f(); } }; struct W { virtual void k(); virtual int v() { return h(); } };",
        &["void V::k() {}", "void W::k() {}"],
    ),
    (
        "two vtables",
        "struct V { virtual int v() { return f(); } }; struct W { virtual int v() { return h(); } };",
        &["void a() { V x; }", "void b() { W x; }"],
    ),
    ("member initializer", "struct M { int x = f(); M() {} };", &["void a() { M x; }"]),
    ("member initializer of an aggregate", "struct M { int x = f(); };", &["void a() { M x{}; }"]),
    (
        "member initializer of an implicit constructor",
        "struct M { int x = f(); };",
        &["void a() { M x; }"],
    ),
    ("default argument", "int w(int = f());", &["int a() { return w(); }"]),
    ("lambda", "", &["auto l = [] { return f(); }; int a() { return l(); }"]),
    (
        "static local variable",
        "inline int s() { static int q = f(); return q; }",
        &["int a() { return s(); }"],
    ),
    (
        "alias",
        "extern \"C\" inline int ff() { return h(); }",
        &["extern \"C\" int e() __attribute__((alias(\"ff\")));"],
    ),
    ("used", "", &["__attribute__((used)) inline int a() { return f(); }"]),
    (
        "function template",
        "template<class T> T t() { return f(); }",
        &["template<> int t<int>() { return f(); }"],
    ),
    (
        "destructor that may throw",
        "struct D { ~D() noexcept(false); };",
        &["D::~D() noexcept(false) { h(); }", "int a() { D d; return f(); }"],
    ),
    (
        "lambda returned",
        "",
        &["auto mk() { return [] { return f(); }; } int a() { return mk()(); }"],
    ),
    (
        "member of a local class",
        "",
        &[
            "auto mk() { struct L { int m() { return f(); } }; return L(); } int a() { return mk().m(); }",
        ],
    ),
    (
        "used variable",
        "",
        &["__attribute__((used)) static int u = 1;", "__attribute__((used)) static int v = f();"],
    ),
    (
        "extern thread-local variable",
        "extern thread_local int t;",
        &["int a() { return t; }", "thread_local int t = f();"],
    ),
    (
        "explicit instantiation",
        "template<int> int t() { return f(); }",
        &["int a() { return t<0>(); }", "template int t<0>();"],
    ),
    (
        "explicit instantiation of a class",
        "template<int> struct T { int m() { return f(); } virtual ~T() { h(); } };",
        &["int a() { return T<0>().m(); }", "template struct T<0>;"],
    ),
    (
        "used instantiation",
        "template<int> __attribute__((used)) int t() { return f(); }",
        &["int a() { return t<0>(); }", "int b() { return t<1>(); }"],
    ),
    (
        "instantiation by an unused function",
        "template<int> int t() { return f(); }",
        &[
            "inline int p() { return t<1>() + t<0>(); }",
            "int a() { return t<0>(); }",
            "int b() { return t<1>(); }",
        ],
    ),
];

/// What code generation asks about a place, beside the order of the
/// declarations.
const PLACES: &[(&str, &str, &[&str])] = &[
    (
        "nothing",
        "",
        &[
            "int s = 3;",
            "int a() { return f(); }",
            "int stay() { return s; }",
            "int b() { return a() + g(); }",
        ],
    ),
    (
        "explicit instantiation of a function",
        "template<int> int t() { return 1; }",
        &["int a() { return t<0>(); }", "template int t<0>();"],
    ),
    (
        "explicit instantiation of a class",
        "template<int> struct T { virtual ~T(); int m() { return 1; } }; template<int I> T<I>::~T() {}",
        &["int a() { return T<0>().m(); }", "template struct T<0>;"],
    ),
    (
        "explicit instantiation after its declaration",
        "template<int> struct T { int m() { return 1; } }; extern template struct T<0>;",
        &["int a() { return T<0>().m(); }", "template struct T<0>;"],
    ),
    (
        "explicit instantiation of a static data member",
        "template<int> struct T { static int m; }; template<int I> int T<I>::m = h();",
        &["int a = T<0>::m;", "template int T<0>::m;"],
    ),
    (
        "explicit instantiation before the definition",
        "template<int> int t();",
        &[
            "int a() { return t<0>(); }",
            "template int t<0>();",
            "template<int> int t() { return f(); }",
        ],
    ),
    ("class returned", "struct C;", &["C d(C);", "auto p = &d;", "struct C { int a; };"]),
    (
        "class returned by an instantiation",
        "template<class T> struct S { int a; };",
        &["S<int> d(S<int>);", "auto p = &d;", "S<int> c;"],
    ),
    (
        "class pointed to",
        "struct C; int d(C&);",
        &["int a(C& c) { return d(c); }", "struct C { int a; };"],
    ),
    (
        "class of a thunk",
        "struct C; struct A { virtual C* m(); }; struct B { virtual C* m(); virtual int k(C&); };",
        &[
            "struct D : A, B { C* m(); int k(C&); };",
            "C* D::m() { return 0; }",
            "struct C { int a; };",
        ],
    ),
    (
        "class in a member initializer",
        "struct C; C d(C); struct H { C (*p)(C) = &d; };",
        &["H x;", "H a() { return H(); }", "struct C { int a; };"],
    ),
    ("inline variable", "inline int v = h();", &["int a() { return v; }", "int b = v;"]),
    (
        "constant static data member of a template",
        "template<class T> struct S { static constexpr int v = sizeof(T); }; const int& id(const int& i) { return i; }",
        &[
            "int a() { return id(S<int>::v); }",
            "int b() { return id(S<long>::v) + id(S<int>::v); }",
        ],
    ),
    (
        "static data member of a template",
        "template<class T> struct S { static int v; }; template<class T> int S<T>::v = f();",
        &["int a() { return S<int>::v; }", "int b = S<long>::v;"],
    ),
    (
        "variable template",
        "template<class T> const int v = sizeof(T); const int& id(const int& i) { return i; }",
        &["int a() { return id(v<int>); }", "int b() { return id(v<long>); }"],
    ),
    (
        "static data member defined between its uses",
        "template<class T> struct S { static const int v; }; const int& id(const int& i) { return i; }",
        &[
            "int a() { return id(S<int>::v); }",
            "template<class T> const int S<T>::v = 3;",
            "int b() { int x[S<int>::v]; return sizeof x; }",
        ],
    ),
    (
        "constexpr instantiation of an unnamed class",
        "namespace { template<class T> constexpr int t(T*) { return 1; } }",
        &[
            "static struct { int m; } u; int a() { return u.m; }",
            "static struct { int m; } w; constexpr int k = t(&w);",
            "int b() { return t(&u) + t(&w); }",
        ],
    ),
    (
        "constexpr instantiation of a lambda",
        "template<class T> constexpr int t(T) { return 1; }",
        &[
            "auto l = [] { return f(); }; int a() { return t(l); }",
            "auto m = [] { return h(); }; constexpr int k = t(m);",
            "int b() { return l() + m(); }",
        ],
    ),
    (
        "key function",
        "struct V { virtual ~V(); virtual void q(); };",
        &["void V::q() {}", "int a() { V v; return f(); }", "V::~V() {}"],
    ),
    (
        "weak redeclaration",
        "",
        &["int w() { return 1; }", "int a() { return w(); }", "int w() __attribute__((weak));"],
    ),
    (
        "inline function defined later",
        "inline int k();",
        &["int a() { return k(); }", "inline int k() { return f(); }", "int b() { return k(); }"],
    ),
    (
        "extern variable",
        "struct C; extern C c;",
        &["C* a() { return &c; }", "struct C { int a; };", "C c;"],
    ),
];

/// The verdict of every pair of the units `texts`, held against their IR.
#[derive(Default)]
struct Held {
    equal: usize,
    /// Equal, with other IR.
    wrong: Vec<String>,
    /// Not equal, with other IR.
    other: usize,
    /// Not equal, with the same IR.
    missed: Vec<String>,
}

/// Compares each two of the units, or the first with every other.
fn held(texts: &[String], all: bool) -> Held {
    let dir = scratch::scratch("outcome-orders");
    let p = dir.join("unit.cpp");
    let units: Vec<_> = texts
        .iter()
        .map(|text| {
            std::fs::write(&p, text).unwrap();
            let input = alone(&p, &["-Wno-everything"]);
            let outcome = side(&input, &Map::Identity).unwrap().outcome;
            assert_ne!(compare(&outcome, &outcome).unit, UnitVerdict::Different, "{text}");
            (text, outcome, ir_of(&input).unwrap())
        })
        .collect();
    let mut out = Held::default();
    for (i, (before, one, ir)) in units.iter().enumerate().take(if all { usize::MAX } else { 1 }) {
        for (after, two, other) in &units[i + 1..] {
            let equal = compare(one, two).unit == UnitVerdict::Equal;
            let mut d = ir_difference(ir, other, &Map::Identity);
            if equal {
                d += &order_difference(ir, other, &Map::Identity);
            }
            assert!(!equal || !model_objects(one, two), "{before}\n{after}\n{d}");
            out.equal += usize::from(equal);
            if equal && !d.is_empty() {
                out.wrong.push(format!("{before}\n{after}\n{d}"));
            } else if !equal && d.is_empty() {
                out.missed.push(format!("{before}\n{after}"));
            }
            out.other += usize::from(!equal && !d.is_empty());
        }
    }
    out
}

/// Every order of `pieces`, one below the other.
fn orders(pieces: &[&str]) -> Vec<String> {
    if pieces.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        let mut left = pieces.to_vec();
        let first = left.remove(i);
        out.extend(orders(&left).into_iter().map(|o| format!("{first}\n{o}")));
    }
    out
}

/// `pieces` in one namespace, first in one block and then with it closed and
/// opened again at every set of places between them.
fn splits(pieces: &[&str]) -> Vec<String> {
    (0..1_u32 << (pieces.len() - 1))
        .map(|cuts| {
            let mut out = "namespace n {\n".to_owned();
            for (i, piece) in pieces.iter().enumerate() {
                out += piece;
                out += if cuts >> i & 1 == 1 { "\n}\nnamespace n {\n" } else { "\n" };
            }
            out + "}\n"
        })
        .collect()
}

const CALLS: &str = "inline int h() { return 1; } inline int f() { return h(); }";

/// Runs `check` for each case on four threads, and gives what it returns.
fn each_case<T: Send>(
    cases: &[(&'static str, &str, &[&str])],
    check: &(dyn Fn(&str, &[&str]) -> T + Sync),
) -> Vec<(&'static str, T)> {
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    let mine = cases.iter().enumerate().filter(|(i, _)| i % 4 == t);
                    mine.map(|(i, (what, before, user))| (i, *what, check(before, user)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut out: Vec<_> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
        out.sort_by_key(|c| c.0);
        out.into_iter().map(|(_, what, found)| (what, found)).collect()
    })
}

/// Whatever makes code generation emit an inline function, in every order
/// with the other users: never equal with other IR. Shown with
/// `--nocapture`: how each kind reads.
#[test]
fn no_order_of_the_users_of_a_function_is_equal_with_other_ir() {
    let found = each_case(USERS, &|before, user| {
        let mut pieces = user.to_vec();
        pieces.extend(["int g() { return h(); }", "int z() { return 1; }"]);
        let texts = orders(&pieces);
        held(&texts.iter().map(|o| format!("{CALLS}\n{before}\n{o}")).collect::<Vec<_>>(), true)
    });
    let mut wrong = String::new();
    for (what, h) in found {
        let Held { equal, wrong: w, other, missed } = h;
        println!(
            "{what}: equal {equal}, wrong {}, other {other}, not decided {}",
            w.len(),
            missed.len()
        );
        if let Some(first) = w.first() {
            let _ = writeln!(wrong, "== {what}: {}\n{first}", w.len());
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A namespace that is closed and opened again between two declarations:
/// what is emitted while a block is open, and which classes are complete when
/// it ends, can change with it.
#[test]
fn a_block_that_is_split_is_equal_only_with_equal_ir() {
    let mut cases = USERS.to_vec();
    cases.extend(PLACES);
    let found = each_case(&cases, &|before, user| {
        let mut pieces = vec!["int g() { return h(); }"];
        pieces.extend(user);
        pieces.push("int z() { return 1; }");
        let texts = splits(&pieces);
        held(
            &texts
                .iter()
                .map(|o| format!("namespace n {{ {CALLS}\n{before} }}\n{o}"))
                .collect::<Vec<_>>(),
            false,
        )
    });
    let mut wrong = String::new();
    for (what, h) in found {
        let Held { equal, wrong: w, other, missed } = h;
        println!(
            "{what}: equal {equal}, wrong {}, other {other}, not decided {}",
            w.len(),
            missed.len()
        );
        if let Some(first) = w.first() {
            let _ = writeln!(wrong, "== {what}: {}\n{first}", w.len());
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Three functions `a`, `s` and `b` of one block that call each other as
/// `calls` says, each declared before the first definition, and their users
/// behind the block. `how` has the specifiers before `F` and what follows the
/// parameters after it. With `moved` only `s` is still in the namespace `old`.
fn wrapped(how: &str, calls: &[(char, char)], users: &str, moved: bool) -> String {
    let (specifiers, after) = how.split_once('F').unwrap();
    let place = |f: char| if moved && f != 's' { "app" } else { "old" };
    let head = |f: char| format!("{specifiers}bool {f}(unsigned char c){after}");
    let mut parts: Vec<_> = "asb".chars().map(|f| (place(f), format!("{};", head(f)))).collect();
    for f in "asb".chars() {
        let mut value = format!("c == '{f}'");
        for (_, callee) in calls.iter().filter(|c| c.0 == f) {
            let _ = write!(value, " || {}::{callee}(c)", place(*callee));
        }
        if !calls.iter().any(|c| c.0 == f) && !how.contains("constexpr") {
            value += " || ext(c)";
        }
        parts.push((place(f), format!("{} {{ return {value}; }}", head(f))));
    }
    let mut out = String::new();
    for run in parts.chunk_by(|x, y| x.0 == y.0) {
        let _ = writeln!(out, "namespace {} {{", run[0].0);
        for (_, text) in run {
            let _ = writeln!(out, "{text}");
        }
        out += "}\n";
    }
    for (i, f) in users.chars().enumerate() {
        let _ = writeln!(out, "bool u{i}(unsigned char c) {{ return {}::{f}(c); }}", place(f));
    }
    out
}

/// A block of small functions, of which one in the middle stays when the
/// others move: the block is closed and opened again around it, and nothing
/// changes its place. The callee can throw or not, and is in each part.
#[test]
fn a_move_around_a_function_that_stays_changes_no_order() {
    let dir = scratch::scratch("outcome-wrap");
    let map = Map::Move {
        from: "old".to_owned(),
        to: "app".to_owned(),
        names: Some(vec!["a".to_owned(), "b".to_owned()]),
        stay: vec!["s".to_owned()],
        there: Vec::new(),
    };
    let edges = [('a', 's'), ('a', 'b'), ('s', 'a'), ('s', 'b'), ('b', 'a'), ('b', 's')];
    let mut calls: Vec<Vec<(char, char)>> = edges.map(|e| vec![e]).to_vec();
    for (i, one) in edges.iter().enumerate() {
        calls.extend(edges[i + 1..].iter().map(|two| vec![*one, *two]));
    }
    let check = |thread: usize, ext: &str, how: &str| {
        let p = dir.join(format!("unit{thread}.cpp"));
        let read = |text: &str, map: &Map| {
            std::fs::write(&p, format!("{ext}\n{text}")).unwrap();
            let input = alone(&p, &["-Wno-everything"]);
            (side(&input, map).unwrap().outcome, ir_of(&input).unwrap())
        };
        for calls in &calls {
            for users in ["ab", "sb", "bs", "bsa"] {
                let [before, after] = [false, true].map(|moved| wrapped(how, calls, users, moved));
                let ((one, ir), (two, other)) = (read(&before, &map), read(&after, &Map::Identity));
                let text = format!("{ext}\n{before}\n{after}");
                assert_eq!(ir_difference(&ir, &other, &map), "", "{text}");
                assert_eq!(order_difference(&ir, &other, &map), "", "{text}");
                assert_eq!(compare(&one, &two).unit, UnitVerdict::Equal, "{text}");
                assert_eq!(one.order.sequence, two.order.sequence, "{text}");
                assert!(!model_objects(&one, &two), "{text}");
            }
        }
    };
    let check = &check;
    std::thread::scope(|s| {
        for (i, ext) in ["bool ext(int);", "bool ext(int) noexcept;"].into_iter().enumerate() {
            s.spawn(move || ["inline F", "F"].map(|how| check(2 * i, ext, how)));
            s.spawn(move || {
                ["inline constexpr F", "inline F noexcept"].map(|how| check(2 * i + 1, ext, how))
            });
        }
    });
}

#[test]
fn a_member_list_names_a_bound_follower_without_its_owner() {
    let dir = scratch::scratch("outcome-member-owner");
    let text = "namespace acme { inline int seen(){return 0;} }
        namespace legacy { template<class T> struct W { W(T){} friend int g(W){return 1;} };
        W(int)->W<long>; inline int f(){return 1;} }
        int use(){ legacy::W w(1); return g(w)+legacy::f(); }";
    let after = text
        .replace("inline int f()", "} namespace acme { inline int f()")
        .replace("legacy::f()", "acme::f()");
    write_pair(&dir, &[("before.cpp", text), ("after.cpp", &after)]);
    for name in ["g", "<deduction guide for W>"] {
        let e = parse_expect(&format!("move legacy -> acme: f, {name}\nunit equal\n"), false);
        assert_eq!(
            pair(&dir, &e).unwrap(),
            format!("member list names {name} without its owner\n")
        );
        let with_owner =
            parse_expect(&format!("move legacy -> acme: W, {name}\nunit equal\n"), false);
        let (input, _) = inputs(&dir, &with_owner);
        try_side(&input, &with_owner.map).unwrap().unwrap();
    }
}

/// An implicit member of `K` that code generation emits: the members of its
/// `Part`, what a call can ask to have it declared, and a function that uses
/// it. `Part` has no more than that: with a choice of its members the front
/// end declares those of `K` with the class.
const IMPLICIT: &[(&str, &str, &str, &str)] = &[
    (
        "copy",
        "Part(const Part &) SPEC BODY",
        "K(lv<const K, T>())",
        "K u(const K &a) { return a; }",
    ),
    (
        "move",
        "Part(Part &&) SPEC BODY",
        "typename id<K, T>::type(static_cast<typename id<K, T>::type &&>(lv<K, T>()))",
        "K u(K &a) { return static_cast<K &&>(a); }",
    ),
    ("default", "", "typename id<K, T>::type()", "K *u() { return new K; }"),
    (
        "copy assignment",
        "void operator=(const Part &) SPEC BODY",
        "lv<K, T>() = lv<const K, T>()",
        "void u(K &a, const K &b) { a = b; }",
    ),
    (
        "move assignment",
        "void operator=(Part &&) SPEC BODY",
        "lv<K, T>() = static_cast<K &&>(lv<K, T>())",
        "void u(K &a, K &b) { a = static_cast<K &&>(b); }",
    ),
    ("destructor", "~Part() SPEC BODY", "lv<K, T>().~K()", "void u(K *a) { a->~K(); }"),
    (
        "several",
        "Part(const Part &) SPEC BODY ~Part() SPEC BODY",
        "K(lv<const K, T>())",
        "int u(const K &a) { K b(a); K c(b); return 1; }",
    ),
];

/// The namespace `old` with two classes whose implicit members are used, in
/// the order `users`. In `neu`, where a call stands before the users, `old`'s
/// candidates arrive with a move, and each of `early` that is tried declares
/// the member of its class. No written declaration changes its place.
fn first_needed(
    (asks, user): (&str, &str),
    (part, class): (&str, &str),
    early: &[u8],
    users: [u8; 2],
    (ext, ns): (&str, &str),
) -> String {
    let name =
        |text: &str, i: u8| text.replace('K', &format!("K{i}")).replace("u(", &format!("u{i}("));
    let mut out = format!(
        "bool ext(){ext};\nnamespace {ns} {{\ntemplate<class K, class T> K &lv();\n\
         template<class K, class T> struct id {{ using type = K; }};\n{part}\n"
    );
    for i in [0, 1] {
        out += &name(class, i);
        let _ = writeln!(
            out,
            "\ntemplate<class T, class X = decltype({}), class = typename T::none> void f{i}(T);",
            name(asks, i)
        );
    }
    out += "}\nnamespace neu {\nvoid f0(long);\nvoid f1(long);\nvoid g() {";
    for i in early {
        let _ = write!(out, " f{i}(0);");
    }
    let _ = writeln!(out, " }}\n}}\nnamespace {ns} {{");
    for i in users {
        let _ = writeln!(out, "{}", name(user, i));
    }
    out + "}\n"
}

/// An implicit member is declared when something first asks for it, a
/// candidate that is not chosen too. That order reaches neither the IR nor
/// the digest: what counts is where emitted code first uses the member.
#[test]
fn the_order_in_which_implicit_members_are_declared_changes_nothing() {
    let classes = [
        "struct K { Part p; };",
        "struct M { Part p; }; struct K { M m; };",
        "struct V { virtual ~V() noexcept(false) {} };
         struct K : V { Part p; };",
        "template<class T> struct K_ { Part p; };
         template struct K_<int>; using K = K_<int>;",
        "template<class T> struct K_ { Part p; };
         using K = K_<int>;",
    ];
    let dir = scratch::scratch("outcome-implicit");
    let map = Map::Move {
        from: "old".to_owned(),
        to: "neu".to_owned(),
        names: None,
        stay: Vec::new(),
        there: Vec::new(),
    };
    // The live functions as the front end declared them.
    let functions = |o: &UnitOutcome| {
        let live = o.rows.iter().filter(|(_, r)| r.live && r.kind == RowKind::Function);
        let mut all: Vec<_> = live.map(|(key, r)| (r.decl.index(), *key)).collect();
        all.sort_unstable();
        all.into_iter().map(|(_, key)| key).collect::<Vec<_>>()
    };
    let check = |i: usize, members: &str, asks: &str, user: &str| -> (usize, usize) {
        let part = |spec: &str| {
            format!("struct Part {{ Part() SPEC BODY {members} }};")
                .replace("BODY", "{ ext(); }")
                .replace("SPEC", spec)
        };
        let parts = [part("noexcept(false)"), part("noexcept"), part("")];
        let p = dir.join(format!("unit{i}.cpp"));
        let read = |text: &str, map: &Map| {
            std::fs::write(&p, text).unwrap();
            let input = alone(&p, &["-Wno-everything"]);
            (side(&input, map).unwrap().outcome, ir_of(&input).unwrap())
        };
        let (mut pairs, mut declared) = (0, 0);
        // Without a specification `nounwind` is read from the bodies that are
        // emitted already, so this alone shows the order of emission.
        let specs = [(0, ""), (1, ""), (2, ""), (2, " noexcept")];
        for (part, ext) in specs.map(|(i, ext): (usize, _)| (&parts[i], ext)) {
            for class in classes {
                let class = class.replace('V', "VK").replace('M', "MK");
                for early in [&[0][..], &[1], &[0, 1], &[1, 0]] {
                    for users in [[0, 1], [1, 0]] {
                        let text = |ns| {
                            first_needed((asks, user), (part, &class), early, users, (ext, ns))
                        };
                        let (before, after) = (text("old"), text("neu"));
                        let ((one, ir), (two, other)) =
                            (read(&before, &map), read(&after, &Map::Identity));
                        assert_eq!(ir_difference(&ir, &other, &map), "", "{before}");
                        assert_eq!(order_difference(&ir, &other, &map), "", "{before}");
                        assert_eq!(compare(&one, &two).unit, UnitVerdict::Equal, "{before}");
                        assert!(!model_objects(&one, &two), "{before}");
                        pairs += 1;
                        declared += usize::from(functions(&one) != functions(&two));
                    }
                }
            }
        }
        (pairs, declared)
    };
    let check = &check;
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    let mine = IMPLICIT.iter().enumerate().filter(|(i, _)| i % 4 == t);
                    mine.map(|(i, (what, members, asks, user))| {
                        (*what, check(i, members, asks, user))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        for (what, found) in threads.into_iter().flat_map(|t| t.join().unwrap()) {
            let (pairs, declared) = found;
            println!("{what}: {pairs} pairs, {declared} with another order of the declarations");
            assert!(declared > 0, "{what}: no member is declared earlier");
        }
    });
}

/// An instantiation that a call can ask for: the templates, a candidate of
/// `f(0)` that makes it and is not chosen, and the functions that use it.
const INSTANTIATED: &[(&str, &str, &str, &[&str])] = &[
    (
        "class",
        "template<class T> struct W { T t; W(T a) : t(a) { ext(); } ~W() { ext(); } T get() const { return t; } };",
        "void f(W<int>);",
        &["int a() { return W<int>(1).get(); }", "long b() { return W<long>(1).get(); }"],
    ),
    (
        "class that nothing uses",
        "template<class T> struct W { T t; W(T a) : t(a) { ext(); } ~W() { ext(); } T get() const { return t; } };",
        "void f(W<int>);",
        &["long b() { return W<long>(1).get(); }", "short c() { return W<short>(1).get(); }"],
    ),
    (
        "class with a deduced candidate",
        "template<class T> struct W { T t; W(T a) : t(a) { ext(); } ~W() { ext(); } T get() const { return t; } };",
        "template<class T> void f(W<T>); void f(W<W<int>>);",
        &["int a() { return W<int>(1).get(); }", "long b() { return W<long>(1).get(); }"],
    ),
    (
        "class with implicit members",
        "struct P { P(const P &) { ext(); } P(int) {} }; template<class T> struct W { T t; P p; W(T a) : t(a), p(1) {} };",
        "void f(W<int>);",
        &["W<int> a(W<int> &w) { return w; }", "W<long> b(W<long> &w) { return w; }"],
    ),
    (
        "static data member",
        "template<class T> struct W { static inline T s = T(ext()); W(T) {} };",
        "void f(W<int>);",
        &["int a() { return W<int>::s; }", "long b() { return W<long>::s; }"],
    ),
    (
        "friend",
        "template<class T> struct W { W(T) {} friend int fr(const W &) { return ext(); } };",
        "void f(W<int>);",
        &["int a() { return fr(W<int>(1)); }", "int b() { return fr(W<long>(1)); }"],
    ),
    (
        "vtable",
        "template<class T> struct W { W(T) {} virtual T get() { return T(ext()); } virtual ~W() {} };",
        "void f(W<int>);",
        &["int a() { W<int> w(1); return w.get(); }", "long b() { W<long> w(1); return w.get(); }"],
    ),
    (
        "deduced result",
        "template<class T> auto make(T t) { ext(); return t; }",
        "template<class T, class = decltype(make(T())), class = typename T::none> void f(T);",
        &["int a() { return make(1); }", "long b() { return make(1L); }"],
    ),
    (
        "deduced result, unused",
        "template<class T> auto make(T t) { ext(); return t; }",
        "template<class T, class = decltype(make(T())), class = typename T::none> void f(T);",
        &["short c() { return make(short(1)); }", "long b() { return make(1L); }"],
    ),
    (
        "deduced result that calls",
        "template<class T> T help(T t) { ext(); return t; } template<class T> auto make(T t) { return help(t); }",
        "template<class T, class = decltype(make(T())), class = typename T::none> void f(T);",
        &["int a() { return help(1) + make(1); }", "long b() { return make(1L); }", "int c() { return help(1); }"],
    ),
    (
        "deduced result that calls, unused",
        "template<class T> T help(T t) { ext(); return t; } template<class T> auto make(T t) { return help(t); }",
        "template<class T, class = decltype(make(T())), class = typename T::none> void f(T);",
        &["long b() { return help(1L); }", "int c() { return help(1); }"],
    ),
    (
        "chain",
        "template<class T> T last(T t) { ext(); return t; } template<class T> T mid(T t) { return last(t); }
         template<class T> auto make(T t) { return last(t); }",
        "template<class T, class = decltype(make(T())), class = typename T::none> void f(T);",
        &["int a() { return mid(1); }", "int c() { return last(1); }", "long b() { return mid(1L); }"],
    ),
    (
        "constant function",
        "template<class T> constexpr int size(T) { return sizeof(T); }",
        "template<class T, int = size(T()), class = typename T::none> void f(T);",
        &["int a() { return size(1); }", "int b() { return size(1L); }"],
    ),
    (
        "constant function that calls",
        "template<class T> constexpr int part(T) { return sizeof(T); } template<class T> constexpr int size(T t) { return part(t); }",
        "template<class T, int = size(T()), class = typename T::none> void f(T);",
        &["int a() { return size(1); }", "int b() { return size(1L); }", "int c() { return part(1); }"],
    ),
    (
        "constant variable",
        "template<class T> constexpr int size = sizeof(T);",
        "template<class T, int = size<T>, class = typename T::none> void f(T);",
        &["const int *a() { return &size<int>; }", "const int *b() { return &size<long>; }"],
    ),
    (
        "variable",
        "template<class T> inline T var = T(ext());",
        "template<class T, class = decltype(var<T>), class = typename T::none> void f(T);",
        &["int a() { return var<int>; }", "long b() { return var<long>; }"],
    ),
    (
        "exception specification",
        "template<class T> constexpr bool is(T) { return sizeof(T) > 4; } template<class T> void n(T) noexcept(is(T())) { ext(); }",
        "template<class T, bool = noexcept(n(T())), class = typename T::none> void f(T);",
        &["void a() { n(1); }", "void b() { n(1L); }"],
    ),
    (
        "generic closure",
        "inline auto call = [](auto x) { ext(); return x; };",
        "template<class T, class = decltype(call(T())), class = typename T::none> void f(T);",
        &["int a() { return call(1); }", "long b() { return call(1L); }"],
    ),
    (
        "default argument",
        "template<class T> T zero() { return T(ext()); } template<class T> struct W { T t; W(T a, T b = zero<T>()) : t(a + b) {} };",
        "void f(W<int>);",
        &["int a() { return W<int>(1).t; }", "long b() { return W<long>(1).t; }", "int c() { return zero<int>(); }"],
    ),
];

/// A candidate that arrives with a move and is not chosen can instantiate
/// something before anything else asks for it. Never equal with other IR.
#[test]
fn an_arriving_candidate_that_instantiates_is_equal_only_with_equal_ir() {
    let map = Map::Move {
        from: "old".to_owned(),
        to: "neu".to_owned(),
        names: None,
        stay: Vec::new(),
        there: Vec::new(),
    };
    let dir = scratch::scratch("outcome-instantiated");
    let mut wrong = String::new();
    for (what, templates, candidate, users) in INSTANTIATED {
        let (mut n, mut same, mut re) = ([0; 4], 0, [0; 2]);
        let mut first = String::new();
        for users in orders(users) {
            for ext in ["", " noexcept"] {
                let text = |ns: &str| {
                    format!(
                        "int ext(){ext};\nnamespace {ns} {{\n{templates}\n{candidate}\n}}\n\
                         namespace neu {{\nvoid f(long);\nvoid g() {{ f(0); }}\n}}\n\
                         namespace {ns} {{\n{users}}}\n"
                    )
                };
                let read = |text: &str, map: &Map| {
                    let p = dir.join("unit.cpp");
                    std::fs::write(&p, text).unwrap();
                    let input = alone(&p, &["-Wno-everything"]);
                    (side(&input, map).unwrap().outcome, ir_of(&input).unwrap())
                };
                let ((one, ir), (two, other)) =
                    (read(&text("old"), &map), read(&text("neu"), &Map::Identity));
                let c = compare(&one, &two);
                let equal = c.unit == UnitVerdict::Equal;
                let mut d = ir_difference(&ir, &other, &map);
                if equal {
                    d += &order_difference(&ir, &other, &map);
                }
                n[usize::from(!equal) * 2 + usize::from(!d.is_empty())] += 1;
                same += usize::from(one.order.sequence == two.order.sequence);
                re[usize::from(!equal)] += usize::from(
                    defined_in_order(&ir, Some(&map)) != defined_in_order(&other, None),
                );
                if equal && !d.is_empty() {
                    let _ = writeln!(wrong, "== {what}\n{}\n{d}", text("neu"));
                } else if !equal && !d.is_empty() && first.is_empty() {
                    first = format!("    {:?}\n    {d}", c.unit);
                    for r in c.rows.iter().filter(|r| r.live && r.verdict != RowVerdict::Equal) {
                        let _ = write!(first, "    {:?}", r.verdict);
                    }
                }
            }
        }
        println!(
            "{what}: equal {}, wrong {}, not decided {}, other {}; same sequence {same}; defines reordered: equal {}, not equal {}\n{first}",
            n[0], n[1], n[2], n[3], re[0], re[1]
        );
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Keep a class completion after f so the sequence walk follows the
/// initializers. The number of paths doubles at each step.
#[test]
fn shared_member_initializers_do_not_expand_once_per_path() {
    let mut cross = String::from("struct S { int a0 = 1; int b0 = 1;");
    let mut braced = String::from("struct S { int m0{1};");
    for i in 1..=24 {
        let prev = i - 1;
        for member in ['a', 'b'] {
            write!(cross, " int {member}{i} = a{prev} + b{prev};").unwrap();
        }
        write!(braced, " int m{i}{{m{prev} + m{prev}}};").unwrap();
    }
    for (mut text, last) in [(cross, "a24"), (braced, "m24")] {
        write!(text, " }}; int f() {{ S s; return s.{last}; }}").unwrap();
        text.push_str(" struct Late {}; int g() { Late l; (void)l; return 0; }");
        let start = std::time::Instant::now();
        units_are(&[(&text, &text)], UnitVerdict::Equal);
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "{last}");
    }
}

/// Known false equal; the alignment a use sees is that of the redeclaration it names.
/// Keep this outside the directory pairs so every equal pair there still has to
/// pass the IR comparison.
#[test]
fn alignment_moves_between_variable_redeclarations() {
    let dir = scratch::scratch("alignment-redeclarations");
    for (before, after, op, expected) in [
        (
            "__attribute__((aligned(64))) extern int x;\nvoid g(int v) { x = v; }\nextern int x;",
            "extern int x;\nvoid g(int v) { x = v; }\n__attribute__((aligned(64))) extern int x;",
            "store i32",
            (64, 4),
        ),
        (
            "struct S { static int x; };\nint g() { return S::x; }\n__attribute__((aligned(64))) int S::x = 1;",
            "struct S { __attribute__((aligned(64))) static int x; };\nint g() { return S::x; }\nint S::x = 1;",
            "load i32",
            (4, 64),
        ),
    ] {
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let expect = format!("identity\nargs --target={target}\nunit equal\n");
            write_pair(&dir, &[("expect", &expect), ("before.cpp", before), ("after.cpp", after)]);
            let expected_pair = expect_of(&dir);
            let wrong = pair(&dir, &expected_pair).unwrap();
            assert!(wrong.is_empty(), "{target} {op}: {wrong}");
            let (p, q) = inputs(&dir, &expected_pair);
            let (a, b) = (ir_of(&p).unwrap(), ir_of(&q).unwrap());
            let alignment = |ir: &str| {
                let access = ir.lines().find(|l| l.contains(op) && l.contains("ptr @")).unwrap();
                access.split_once(", align ").unwrap().1.parse::<u32>().unwrap()
            };
            assert_eq!((alignment(&a), alignment(&b)), expected, "{target} {op}");
            assert!(!ir_difference(&a, &b, &expected_pair.map).is_empty(), "{target} {op}");
        }
    }
}

/// A changed overload can decide the unit even when a reader has no key.
/// Two rows can display the same reader name, so check the row list here.
fn changed_lookup(before: &str, after: &str, list: &str, callees: Option<(&str, &str)>) {
    let dir = scratch::scratch("changed-lookup");
    write_pair(&dir, &[("before.cpp", before), ("after.cpp", after)]);
    for target in TARGETS {
        for table in [false, true] {
            let e = parse_expect(
                &format!("move legacy -> acme{list}\nargs {target}\nunit different\n"),
                table,
            );
            let (p, q) = inputs(&dir, &e);
            let first = side(&p, &e.map).unwrap();
            let second = side(&q, &Map::Identity).unwrap();
            let forward = compare(&first.outcome, &second.outcome);
            let found = rows(&forward, &first, &second, false);
            assert_eq!(forward.unit, UnitVerdict::Different, "{target} {list} {found:?}");
            if let Some((removed, added)) = callees {
                let mut want = [
                    (removed, "removed"),
                    (added, "added"),
                    ("f<int *>(int *)", "added"),
                    ("f<int *>(int *)", "unknown Unkeyable(UndecidedQualifier)"),
                    ("main()", "unknown RefersToUnkeyable(UndecidedQualifier)"),
                ]
                .map(|(name, state)| (name.to_owned(), state.to_owned(), true));
                want.sort();
                assert_eq!(found, want);
                let inverse = e.map.inverse(&first, &forward).unwrap();
                let back = side(&q, &inverse).unwrap();
                let original = side(&p, &Map::Identity).unwrap();
                assert_eq!(compare(&back.outcome, &original.outcome).unit, UnitVerdict::Different);
            } else {
                for reader in ["legacy::f<int *>(int *)", "user::g<int *>(int *)"] {
                    assert!(
                        found.iter().any(|(name, state, live)| name == reader
                            && state == "different"
                            && *live),
                        "{target} {before} {found:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn changed_lookup_through_using_directives() {
    let hiding = "namespace w { template<class T> int k(T*) { return 3; } }
namespace legacy { namespace y { template<class T> int k(T) { return 2; } } }
namespace acme { namespace y { using namespace w; } }
namespace u { using namespace legacy::y; using namespace acme::y; }
template<class T> auto f(T t) -> decltype(u::k(t)) { return u::k(t); }
int main() { int x = 0; return f(&x); }";
    let moved = "template<class T> int k(T) { return 2; } ";
    let after = hiding
        .replace(moved, "")
        .replace("using namespace w;", &format!("{moved}using namespace w;"));
    changed_lookup(
        hiding,
        &after,
        ": y::k",
        Some(("w::k<int>(int *)", "acme::y::k<int *>(int *)")),
    );

    let late = "namespace legacy { namespace y {
template<class T> int k(T*) { return 2; }
template<class T> int k(T) { return 4; }
} }
namespace acme { namespace y { template<class T> int k(T**) { return 3; } } }
namespace u { using namespace legacy::y; }
template<class T> auto f(T t) -> decltype(u::k(t)) { return u::k(t); }
namespace u { using namespace acme::y; }
int main() { int x = 0; return f(&x); }";
    let moved = "template<class T> int k(T*) { return 2; }\n";
    let after = late
        .replace(moved, "")
        .replace("template<class T> int k(T**)", &format!("{moved}template<class T> int k(T**)"));
    changed_lookup(
        late,
        &after,
        ": y::k(type-parameter-0-0 *)",
        Some(("legacy::y::k<int>(int *)", "legacy::y::k<int *>(int *)")),
    );
}

/// Give the tagged overloads default arguments and instantiate both readers.
/// The destination's pointer overload wins over the source's value overload.
#[test]
fn changed_lookup_in_template_signatures() {
    let value = "template<class T> int k(T, tag<1> = {}) { return 1; }";
    let pointer = "template<class T> int k(T*, tag<0> = {}) { return 2; }";
    let direct = format!("namespace in {{ {value} }}");
    let sibling = format!("namespace lib {{ {value} }} namespace in {{ using namespace lib; }}");
    let destinations = [
        format!("namespace in {{ {pointer} }}"),
        format!("namespace in {{ inline namespace v {{ {pointer} }} }}"),
        format!("namespace in {{ namespace {{ {pointer} }} }}"),
        format!("namespace dl {{ {pointer} }} namespace in {{ using namespace dl; }}"),
        format!("namespace dl {{ {pointer} }} namespace in {{ using dl::k; }}"),
    ];
    for (i, destination) in destinations.iter().enumerate() {
        for (source, list) in [(&direct, ""), (&direct, ": in::k, f"), (&sibling, "")] {
            // A direct member hides a directive, including the implicit one
            // for an unnamed namespace. Only the sibling loses its callee there.
            if matches!(i, 2 | 3) && source == &direct {
                continue;
            }
            let before=format!("template<int> struct tag {{}};
namespace acme {{ {destination} }}
namespace legacy {{ {source} }}
namespace legacy {{ template<class T> auto f(T t) -> decltype(::legacy::in::k(t)) {{ return ::legacy::in::k(t); }} }}
namespace user {{ template<class T> auto g(T t) -> decltype(::legacy::in::k(t)) {{ return ::legacy::in::k(t); }} }}
int main() {{ int x = 0; return legacy::f(&x) + user::g(&x); }}");
            changed_lookup(&before, &before.replace("legacy", "acme"), list, None);
        }
    }
}

#[test]
fn a_numbered_reservation_crossing_a_definition_changes_the_sequence() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    for suffix in [
        "alias",
        "alias-overload",
        "asm-label",
        "dollar-class",
        "extern-c",
        "file-asm",
        "ifunc",
        "redefine",
        "statement-asm",
        "weakref",
    ] {
        let dir = root.join(format!("sequence-name-{suffix}"));
        for compat in [22, 19] {
            let mut e = expect_of(&dir);
            e.args.push(format!("-fclang-compat={compat}"));
            let (p, q) = inputs(&dir, &e);
            let before = side(&p, &e.map).unwrap().outcome;
            let mut after = side(&q, &Map::Identity).unwrap().outcome;
            assert_ne!(before.order.sequence, after.order.sequence, "{suffix}");
            let actual = compare(&before, &after);
            assert_eq!(
                actual.unit,
                UnitVerdict::Unknown(Some((
                    EditSide::After,
                    UnknownReason::NotCovered(Uncovered::Fact("order of declarations changed"))
                ))),
                "{suffix}"
            );
            after.order.sequence = before.order.sequence;
            let rows = compare(&before, &after);
            if matches!(suffix, "alias" | "alias-overload" | "ifunc" | "weakref") {
                assert!(
                    rows.rows.iter().any(|r| matches!(
                        r.verdict,
                        RowVerdict::Unknown(EditSide::Before, UnknownReason::SymbolNameString)
                    )),
                    "{suffix}"
                );
                assert!(matches!(rows.unit, UnitVerdict::Unknown(_)));
            } else if suffix == "statement-asm" {
                assert_eq!(rows.unit, UnitVerdict::EqualInCore);
            } else {
                assert_eq!(rows.unit, UnitVerdict::Equal);
            }
        }
    }
}

#[test]
fn debug_imports_keep_their_linkage_names_after_a_reservation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    for (suffix, symbol) in [("using", "_ZN1mL1uE3$_1"), ("using-free", "_ZN1mL1uENS_3$_1E")] {
        let dir = root.join(format!("sequence-number-{suffix}"));
        let mut e = expect_of(&dir);
        e.args.push("-g".into());
        let (p, q) = inputs(&dir, &e);
        for input in [p, q] {
            let ir = ir_of(&input).unwrap();
            assert!(ir.contains(&format!("linkageName: \"{symbol}\"")), "{suffix}");
        }
    }
}

#[test]
fn a_declaration_that_declares_nothing_leaves_a_reservation_unreached() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/outcome/sequence-count-declares-nothing");
    for compat in [22, 19] {
        let mut e = expect_of(&dir);
        e.args.push(format!("-fclang-compat={compat}"));
        assert_eq!(pair(&dir, &e).unwrap(), "", "level {compat}");
        assert_eq!(ir_agrees(&dir, &e).unwrap(), "", "level {compat}");
    }
}

#[test]
fn numbering_steps_before_a_reservation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    for (suffix, left, right) in [
        ("sink", &[4][..], &[4][..]),
        ("definition", &[4], &[5]),
        ("enum", &[4, 4], &[4, 5]),
        ("local", &[2], &[3]),
        ("owner", &[0], &[1]),
        ("alias", &[4], &[4]),
        ("alias-free", &[5], &[4]),
        ("before-trailing-member", &[7], &[7]),
    ] {
        let dir = root.join(format!("sequence-number-{suffix}"));
        for compat in [22, 19] {
            let mut e = expect_of(&dir);
            e.args.push(format!("-fclang-compat={compat}"));
            let (p, q) = inputs(&dir, &e);
            for (input, expected) in [(p, left), (q, right)] {
                let actual =
                    run_front_end("kiln++", &input.line, FrontEndOptions::default(), |fe| {
                        kiln_driver::outcome::order_sequence(fe, OutcomeMap::Identity)
                            .unwrap()
                            .events
                            .iter()
                            .filter(|s| s.event.kind == kiln_driver::outcome::OrderEventKind::Name)
                            .map(|s| s.event.before.unwrap())
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
                    .value
                    .unwrap();
                assert_eq!(actual, expected, "{suffix} at {compat}");
            }
        }
    }
}

#[test]
fn the_step_between_two_places_of_a_numbered_reservation() {
    let mut wrong = String::new();
    let prelude = "static auto a = [] {}; using A = decltype(a);
        template<class T> static constexpr int t() { return 1; }";
    for (member, verdict) in [
        ("class Sink;", "equal"),
        ("enum Opaque : int;", "equal"),
        ("class Sink; using Alias = int; static_assert(true);", "equal"),
        ("void sink();", "unknown"),
        ("template<class T> static int h() { return 1; } template int h<A>();", "unknown"),
    ] {
        let before = format!("{prelude} namespace lib {{ {member} enum Mode {{ M = t<A>() }}; }}");
        let after = before.replace(" enum Mode", " } namespace lib { enum Mode");
        wrong += &inline_pair(&before, &after, &format!("identity\nunit {verdict}\n"));
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Every first-use assignment either has a place in the sequence, or is
/// inside a member for which the rows already prevent an equal answer.
fn audit_numbers(dir: &Path, input: &Input) -> Result<(), Lacks> {
    use kiln_driver::front_end::run_front_end_unit;
    use kiln_driver::outcome::{OrderEventKind, order_sequence};
    let mut options = FrontEndOptions::default();
    options.working_directory.clone_from(&input.directory);
    let report = run_front_end_unit("kiln++", &input.line, options, |mut unit| {
        let identity = OutcomeMap::Identity;
        let sequence = order_sequence(&unit.front_end(), identity);
        let out = unit_outcome(&unit.front_end(), identity);
        let Some(touched) = unit.touched_set().unwrap() else {
            return;
        };
        let fe = unit.front_end();
        let ast = fe.ast;
        if dir.ends_with("sequence-name-asm-label") {
            assert_eq!(touched.numbered_early, 1);
        }
        if touched.numbered_early > 0 {
            match sequence {
                Ok(list) => {
                    let names = list.events.iter().filter(|s| s.event.kind == OrderEventKind::Name);
                    assert!(touched.numbered_early <= names.count(), "{input:?}");
                }
                Err(reason) => {
                    // Two non-live names without keys prevent a listing altogether.
                    assert_eq!(
                        reason,
                        UnknownReason::NotCovered(Uncovered::Fact(
                            "order of early names without a key"
                        ))
                    );
                    assert!(touched.numbered_early >= 2, "{input:?}");
                    assert_eq!(out.order.sequence, RowState::Unknown(reason));
                    assert!(matches!(compare(&out, &out).unit, UnitVerdict::Unknown(_)));
                }
            }
        }
        if matches!(
            dir.file_name().unwrap().to_str(),
            Some("sequence-number-alias" | "sequence-number-alias-free")
        ) {
            let [closure] = touched.unplaced_numbers.as_slice() else {
                panic!("{input:?}: {:?}", touched.unplaced_numbers);
            };
            assert!(ast.closure_lambda(*closure).is_some());
        }
        if touched.unplaced_numbers.is_empty() {
            return;
        }
        assert!(matches!(compare(&out, &out).unit, UnitVerdict::Unknown(_)), "{input:?}");
        for member in touched.unplaced_numbers {
            let inside = |d| {
                std::iter::successors(ast.semantic_parent(d), |&p| ast.semantic_parent(p))
                    .any(|p| p == member)
            };
            assert!(
                out.rows.values().chain(&out.unkeyed).any(|r| r.live
                    && r.state
                        == RowState::Unknown(UnknownReason::NotCovered(Uncovered::Fact(
                            "emitted block-scope definition held by no row",
                        )))
                    && inside(r.decl)),
                "{input:?}: {member:?} has no numbering step"
            );
        }
    })
    .unwrap();
    if let (Some(e), Some(dir)) = (&report.first_error, &input.directory)
        && let Some(header) = system_header(&e.message, dir)
    {
        return Err(Lacks(header));
    }
    assert_eq!(report.errors, 0, "{:?} in {input:?}", report.first_error);
    report.value.unwrap();
    Ok(())
}

#[test]
fn every_pair_accounts_for_numbers_taken_during_emission() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/outcome");
    for dir in pairs(&root) {
        let name = dir.file_name().unwrap().to_str().unwrap();
        // Code generation hits its one-global-per-symbol debug assertion for
        // a weakref to a variable the same unit defines as an alias. The pair
        // tests still check the outcome on both sides.
        if name == "weakref-alias-var" {
            continue;
        }
        let mut e = expect_of(&dir);
        if matches!(name, "sequence-number-using" | "sequence-number-using-free") {
            e.args.push("-g".into());
        }
        let (p, q) = inputs(&dir, &e);
        for input in [p, q] {
            if let Err(Lacks(header)) = audit_numbers(&dir, &input) {
                eprintln!("SKIPPED {name}: the host lacks <{header}>");
            }
        }
    }
}
