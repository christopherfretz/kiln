//! The parsed unit itself (spec/driver.md "Start-up facts of the parsed
//! unit", WP-5687): what [`run_front_end_unit`](super::run_front_end_unit)
//! hands its closure: the view of it, and the calls that add to it.

use std::sync::Arc;

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_diag::{DiagEngine, DiagId};
use kiln_parse::{ParseOptions, ParsedTu};
use kiln_pp::{LookupLog, Preprocessor};
use kiln_sema::FinishedSema;
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

use super::{Consulted, FrontEnd, StartupRefusal, StaticInitFacts, UnitEnd};
use crate::args::Args;
use crate::outcome::{self, FrontEndSettings, OutcomeMap, TouchedSet, UnitOutcome};
use crate::toolchain::LangStd;

/// A parsed unit, whole ([`run_front_end_unit`](super::run_front_end_unit)).
///
/// [`Self::front_end`] reads it, before and after
/// [`Self::static_init_facts`], which adds to it.
pub struct ParsedUnit<'u, 'sm> {
    pub(super) sm: &'sm SourceManager,
    pub(super) interner: &'u Arc<Interner>,
    pub(super) engine: &'u DiagEngine<'sm>,
    /// The driver's own, which it reads again to finish its report.
    pub(super) tu: &'u mut ParsedTu,
    /// `None` after a fatal error, and for a unit that continues a
    /// restored precompiled header.
    pub(super) sema: Option<FinishedSema<'u, 'sm>>,
    pub(super) restored: bool,
    pub(super) pp: &'u Preprocessor<'sm, 'u>,
    pub(super) target: &'u Target,
    pub(super) lang: &'u LangStd,
    pub(super) popts: &'u ParseOptions,
    pub(super) main: Option<FileId>,
    pub(super) consulted: &'u [Consulted],
    pub(super) lookups: Option<&'u LookupLog>,
    pub(super) error_diags: &'u [(Option<DiagId>, String)],
    pub(super) args: &'u Args,
    pub(super) search_identity: &'u str,
    pub(super) gcc: &'u crate::gcc_selection::GccSelection,
    pub(super) end: &'u UnitEnd,
}

impl<'sm> ParsedUnit<'_, 'sm> {
    /// The unit as [`run_front_end`](super::run_front_end)'s closure sees
    /// it.
    #[must_use]
    pub fn front_end(&self) -> FrontEnd<'_, 'sm> {
        FrontEnd {
            sm: self.sm,
            interner: self.interner,
            diags: self.engine,
            ast: &self.tu.ast,
            // A query session copies the state, which it can do only at
            // rest.
            sema: self.sema.as_ref().filter(|s| s.is_at_rest()),
            oven: &self.tu.oven,
            pp: self.pp,
            target: self.target,
            lang: self.lang,
            parse_options: self.popts,
            main_file: self.main,
            tokens: self.tu.tokens,
            token_table: self.tu.token_table.as_ref(),
            consulted: self.consulted,
            lookups: self.lookups,
            ambient_log: &self.tu.ambient_log,
            ambient_in_inst_reads: self.tu.ambient_in_inst_reads,
            pos_reads: &self.tu.pos_reads,
            answers: &self.tu.answers,
            ordered_pragmas: &self.tu.ordered_pragmas,
            error_diags: self.error_diags,
            args: self.args,
            search_identity: self.search_identity,
            gcc: self.gcc,
            unit_end: self.end,
        }
    }

    /// Decides how every variable of static or thread storage duration is
    /// initialized and destroyed, and in which order those that need code
    /// start (spec/ast.md §25.7).
    ///
    /// The facts are those of [the option], recorded by the same code. With
    /// the option on they are recorded already, and nothing is evaluated
    /// again. Without it one field can differ: the call's
    /// [`late`](super::VariableStartup::late) is a superset of the
    /// option's; equal on every other field.
    ///
    /// - Every declaration in the answer existed before the call and is a
    ///   variable, or a redeclaration of one, that the tree already showed.
    /// - No variable this unit's code starts is absent from
    ///   [`StaticInitFacts::start_order`]; one that only may be started is
    ///   marked there ([`StartEmission`](super::StartEmission)).
    /// - `static` locals of functions have rows in
    ///   [`StaticInitFacts::variables`] and are never in
    ///   [`StaticInitFacts::start_order`].
    /// - The answer and the refusal are owned and [`Send`].
    ///
    /// # The unit after the call
    ///
    /// The call can be repeated: it gives the same answer, or the same
    /// refusal, and the second one evaluates nothing. The unit stays
    /// readable, with its evaluator and its diagnostics, and a query
    /// session can be opened as before. No declaration number changes. The
    /// first call without the option adds
    ///
    /// - the facts of the variables and the values they were decided by,
    ///   so a dump of the tree shows them (spec/ast.md §25.4);
    /// - constants to the table of values (`Ast::consts`);
    /// - implicit special members nothing had asked for, with what their
    ///   definition needs, after the declarations there were.
    ///
    /// **Whoever digests the whole tree does so on one side of the call
    /// only.** A view taken before it cannot be read after it:
    ///
    /// ```compile_fail,E0502
    /// use kiln_driver::front_end::{FrontEndOptions, run_front_end_unit};
    /// let _ = run_front_end_unit("kiln++", &[], FrontEndOptions::default(), |mut unit| {
    ///     let view = unit.front_end();
    ///     let facts = unit.static_init_facts();
    ///     (facts, view.ast.decls.len())
    /// });
    /// ```
    ///
    /// A new one can:
    ///
    /// ```
    /// use kiln_driver::front_end::{FrontEndOptions, run_front_end_unit};
    /// let _ = run_front_end_unit("kiln++", &[], FrontEndOptions::default(), |mut unit| {
    ///     let before = unit.front_end().ast.decls.len();
    ///     let facts = unit.static_init_facts();
    ///     assert_eq!(facts, unit.static_init_facts());
    ///     (facts, before, unit.front_end().ast.decls.len())
    /// });
    /// ```
    ///
    /// # Diagnostics
    ///
    /// The evaluation is silent. One diagnostic can come from it, that the
    /// native stack is exhausted: call it near the top of the closure's
    /// stack. It is appended to the unit's, directly after the last one of
    /// the parse, and the answer is then [`StartupRefusal::Errors`]. It is
    /// a fatal error, and as after any other no query session can be opened.
    ///
    /// # Errors
    ///
    /// [`StartupRefusal`] when the unit cannot be answered as a whole. One
    /// variable whose evaluation gave no verdict is not a refusal: its row
    /// says [`NotEvaluated`](kiln_ast::static_init::StaticInit::NotEvaluated).
    ///
    /// [the option]: super::FrontEndOptions::static_init_facts
    pub fn static_init_facts(&mut self) -> Result<StaticInitFacts, StartupRefusal> {
        let ParsedTu { ast, oven, .. } = &mut *self.tu;
        if ast.lang_c {
            return Err(StartupRefusal::NotCxx);
        }
        if self.popts.prefix {
            return Err(StartupRefusal::Prefix);
        }
        if !self.end.is_complete() {
            return Err(StartupRefusal::CutShort);
        }
        if self.engine.error_count() != 0 {
            return Err(StartupRefusal::Errors);
        }
        if self.restored {
            return Err(StartupRefusal::Restored);
        }
        if !ast.static_init_facts {
            let sema = self.sema.as_mut().ok_or(StartupRefusal::StateGone)?;
            sema.record_static_init_facts(ast, oven);
            if self.engine.error_count() != 0 {
                // As at the end of a parse with a fatal error.
                self.sema = None;
                return Err(StartupRefusal::Errors);
            }
        }
        let opts =
            EmissionOpts { clang_compat: self.popts.clang_compat, ..EmissionOpts::default() };
        let dtors = self.args.codegen.static_destructors;
        Ok(kiln_abi::startup::static_init_facts(Emit::new(ast, opts), dtors))
    }

    /// Generates the code of the unit, as the command line asks for it, and
    /// holds every function, variable, vtable and class layout it touched
    /// against the live rows of the unit's outcome (spec/driver.md "Outcome
    /// entry"). `None` for a unit with an error or one that is cut short,
    /// for which no code is generated.
    ///
    /// The outcome is that of the unit before the call. Code generation adds
    /// constants, types and class layouts to the tree. No diagnostic of it
    /// is reported.
    ///
    /// # Errors
    ///
    /// The message of code generation when it does not support the unit.
    pub fn touched_set(&mut self) -> Result<Option<TouchedSet>, String> {
        let out = outcome::unit_outcome(&self.front_end(), OutcomeMap::Identity);
        self.touched_set_against(&out)
    }

    /// [`Self::touched_set`], held against `out`.
    fn touched_set_against(&mut self, out: &UnitOutcome) -> Result<Option<TouchedSet>, String> {
        let fe = self.front_end();
        if !fe.error_diags.is_empty() || !fe.unit_end.is_complete() {
            return Ok(None);
        }
        let options = outcome::codegen_options(&fe);
        let config = outcome::walker_config(&fe, &options);
        let settings =
            FrontEndSettings { sm: self.sm, target: self.target, main: self.main, options, config };
        outcome::touched_set(&settings, self.tu, out).map(Some).map_err(|e| e.msg)
    }
}

impl std::fmt::Debug for ParsedUnit<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedUnit")
            .field("front_end", &self.front_end())
            .field("restored", &self.restored)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use kiln_ast::DeclId;
    use kiln_ast::decl::DeclKind;
    use kiln_ast::dump::AstNames;
    use kiln_sema::outcome::{
        Gap, RowKind, RowState, Touch, UnitVerdict, Use, check_touched, compare,
    };

    use super::super::{FrontEndOptions, run_front_end_unit};
    use super::*;

    const SRC: &str = "int f(); int a = f(); int b = 1; struct S { ~S(); } s;\n";

    /// Runs `test` on the unit of `src`.
    fn unit<R: Send>(
        name: &str,
        src: &str,
        on: bool,
        test: impl FnOnce(ParsedUnit<'_, '_>) -> R + Send,
    ) -> R {
        let file = std::env::temp_dir()
            .join(format!("kiln-parsed-unit-{}-{name}.cpp", std::process::id()));
        std::fs::write(&file, src).unwrap();
        let o = FrontEndOptions { static_init_facts: on, ..FrontEndOptions::default() };
        let cl = ["-fsyntax-only".to_owned(), file.to_str().unwrap().to_owned()];
        let r = run_front_end_unit("kiln++", &cl, o, test).unwrap();
        std::fs::remove_file(&file).unwrap();
        r.value.unwrap()
    }

    /// With the option on nothing is evaluated: the table of values does
    /// not grow. Without it the first call evaluates and the second does
    /// not. The answers are the same.
    #[test]
    fn recorded_facts_are_not_evaluated_again() {
        let src = "constexpr int g(int n) { return n * 7919; }\n\
                   int f(); int a = f(); int b = g(3); struct S { ~S(); } s;\n";
        let size = |u: &ParsedUnit<'_, '_>| (u.tu.ast.consts.len(), u.tu.ast.decls.len());
        let on = unit("on", src, true, |mut u| {
            let before = size(&u);
            let facts = u.static_init_facts().unwrap();
            assert_eq!(size(&u), before);
            facts
        });
        let off = unit("off", src, false, |mut u| {
            assert!(!u.tu.ast.static_init_facts);
            let facts = u.static_init_facts().unwrap();
            let after = size(&u);
            assert_eq!(u.static_init_facts().as_ref(), Ok(&facts));
            assert_eq!(size(&u), after);
            facts
        });
        assert_eq!(on, off);
        assert_eq!((on.variables.len(), on.start_order.len()), (3, 2));
    }

    /// The refusals no command line of the entry reaches.
    #[test]
    fn a_unit_without_its_state_is_refused() {
        unit("gone", SRC, false, |mut u| {
            u.sema = None;
            assert_eq!(u.static_init_facts(), Err(StartupRefusal::StateGone));
        });
        unit("restored", SRC, false, |mut u| {
            u.restored = true;
            assert_eq!(u.static_init_facts(), Err(StartupRefusal::Restored));
        });
        unit("prefix", SRC, false, |mut u| {
            let popts = ParseOptions { prefix: true, ..u.popts.clone() };
            u.popts = Box::leak(Box::new(popts));
            assert_eq!(u.static_init_facts(), Err(StartupRefusal::Prefix));
        });
    }

    fn touched(name: &str, src: &str) -> TouchedSet {
        unit(name, src, false, |mut u| u.touched_set().unwrap().unwrap())
    }

    #[test]
    fn a_unit_whose_rows_hold_what_it_touched_has_no_fault() {
        let set = touched(
            "touched",
            "struct A { int a; }; struct B : A { virtual ~B() {} static int s; };\n\
             int B::s = 1; inline int g() { return B::s; }\n\
             int f(B *b) { static int n; delete b; return g() + n++; }\n",
        );
        assert_eq!(set.report.faults, []);
        assert_eq!((set.unknown, set.report.unknown_rows), (None, 0));
        // `n` has no row of its own.
        assert_eq!(set.report.held, 1);
        assert_eq!(set.touched[&Use::Vtable], 1);
        assert_eq!((&set.unaccounted[..], &set.deferred_specs[..]), (&[][..], &[][..]));
    }

    /// No code is generated for a unit with an error.
    #[test]
    fn a_unit_with_an_error_has_no_touched_set() {
        unit("touched-error", "int f() { return x; }\n", false, |mut u| {
            assert_eq!(u.touched_set(), Ok(None));
        });
    }

    /// Entities that this unit does not need, given as touched ones.
    #[test]
    fn a_touched_entity_in_no_live_row_is_a_fault() {
        let src = "inline int unused() { return 1; } struct Idle { int i; };\n\
                   int declared(); template <class T> struct P { T t; };\n\
                   int reader() { return 0; }\n";
        let faults = unit("untouched", src, false, |u| {
            let fe = u.front_end();
            let ast = &u.tu.ast;
            let names = AstNames::for_keys(ast, u.sm);
            let find = |n: &str| {
                let kinds = [DeclKind::Function, DeclKind::CXXRecord];
                let is = |d: &DeclId| {
                    kinds.contains(&ast.decls.get(*d).kind()) && names.decl_key(*d).starts_with(n)
                };
                ast.decls.ids().find(is).unwrap()
            };
            let cfg = outcome::walker_config(&fe, &outcome::codegen_options(&fe));
            let out = outcome::unit_outcome(&fe, OutcomeMap::Identity);
            let reader = Some(find("reader"));
            let touch = |what, n: &str, reader| Touch { what, decl: find(n), reader };
            let touches = [
                touch(Use::Function, "reader", None),
                touch(Use::Function, "unused", reader),
                touch(Use::Layout, "Idle", Some(find("unused"))),
                touch(Use::Function, "declared", None),
                touch(Use::Layout, "P", None),
            ];
            let known = check_touched(ast, u.sm, &cfg, &out, &touches);
            assert_eq!(known.live, 1);
            known.faults.into_iter().map(|f| (f.name, f.gap)).collect::<Vec<_>>()
        });
        let gaps = [
            ("unused()", Gap::NotReached(RowKind::Function)),
            ("Idle", Gap::NotReached(RowKind::Class)),
            ("declared()", Gap::NotDeclared),
            ("P", Gap::Pattern),
        ];
        assert_eq!(faults, gaps.map(|(n, g)| (n.to_owned(), g)));
    }

    /// The outcome of `u`, without the live rows of what is named `lost`:
    /// what an edge that the walk misses leaves.
    fn outcome_without(u: &ParsedUnit<'_, '_>, lost: &[&str]) -> UnitOutcome {
        let mut out = outcome::unit_outcome(&u.front_end(), OutcomeMap::Identity);
        let names = AstNames::for_keys(&u.tu.ast, u.sm);
        for row in out.rows.values_mut().filter(|r| r.live) {
            if lost.iter().any(|n| names.decl_key(row.decl).starts_with(n)) {
                (row.live, row.state) = (false, RowState::NotLive);
            }
        }
        out
    }

    /// The rows of all that needs them are known, and the unit is equal
    /// with itself: a missing row is a fault, whatever needs it.
    #[test]
    fn an_unknown_row_is_the_only_excuse() {
        let src = "struct A { int v; int get() const { return in(); } int in() const { return v; } };\n\
                   int f(A *a) { return a->get(); }\n";
        let set = |lost: &'static [&'static str]| {
            unit("lost", src, false, move |mut u| {
                let out = outcome_without(&u, lost);
                assert_eq!(compare(&out, &out).unit, UnitVerdict::Equal);
                u.touched_set_against(&out).unwrap().unwrap().report
            })
        };
        assert_eq!(set(&[]).faults, []);
        let one = set(&["A::in"]);
        assert_eq!((one.faults.len(), one.masked.len()), (1, 0));
        assert_eq!(one.faults[0].name, "A::in() const");
        assert_eq!(one.faults[0].reader.as_deref(), Some("A::get() const"));
        // `in` is needed by `get`, which is lost too, and that by `f`.
        let two = set(&["A::in", "A::get"]);
        assert_eq!((two.faults.len(), two.masked.len()), (2, 0));
    }

    /// A local entity is accounted for by the row it is written in, and
    /// only when that is live.
    #[test]
    fn a_local_entity_whose_holder_is_not_live_is_a_fault() {
        let src = "int f() { static int n; return n++; }\n";
        let report = |lost: &'static [&'static str]| {
            unit("holder", src, false, move |mut u| {
                let out = outcome_without(&u, lost);
                u.touched_set_against(&out).unwrap().unwrap().report
            })
        };
        let known = report(&[]);
        assert_eq!((known.held, &known.faults[..]), (1, &[][..]));
        let lost = report(&["f"]);
        assert_eq!((lost.held, lost.masked.len()), (0, 0));
        let faults: Vec<_> = lost.faults.into_iter().map(|f| (f.name, f.gap)).collect();
        let gaps = [("f()", Gap::NotReached(RowKind::Function)), ("f()::n", Gap::HolderNotReached)];
        assert_eq!(faults, gaps.map(|(n, g)| (n.to_owned(), g)));
    }

    /// `f`, whose row is unknown, needs `get` first. The row of `get` is
    /// known and live, for `g` refers to it: it does not say that it needs
    /// `in`, and that `f` is unknown is no excuse for it.
    #[test]
    fn a_known_row_on_the_way_to_an_unknown_one_is_no_excuse() {
        let src = "struct A { int v; int get() const { return in(); } int in() const { return v; } };\n\
                   int f(A *a) {\n#pragma STDC FENV_ACCESS ON\n  return a->get(); }\n\
                   int g(A *a) { return a->get(); }\n";
        let report = unit("known-between", src, false, |mut u| {
            let out = outcome_without(&u, &["A::in"]);
            assert!(matches!(compare(&out, &out).unit, UnitVerdict::Unknown(_)));
            u.touched_set_against(&out).unwrap().unwrap().report
        });
        assert_eq!(report.unknown_rows, 1);
        assert_eq!(report.masked, std::collections::BTreeMap::new());
        let faults: Vec<_> = report.faults.into_iter().map(|f| (f.name, f.reader)).collect();
        assert_eq!(faults, [("A::in() const".to_owned(), Some("A::get() const".to_owned()))]);
    }

    /// The row of `f` is unknown, and so is the unit: what `f` needs, and
    /// what that needs, is counted.
    #[test]
    fn what_an_unknown_row_needs_is_counted() {
        let src = "struct A { int v; int get() const { return in(); } int in() const { return v; } };\n\
                   int f(A *a) {\n#pragma STDC FENV_ACCESS ON\n  return a->get(); }\n";
        let report = unit("masked", src, false, |mut u| {
            let out = outcome_without(&u, &[]);
            assert!(matches!(compare(&out, &out).unit, UnitVerdict::Unknown(_)));
            u.touched_set_against(&out).unwrap().unwrap().report
        });
        assert_eq!(report.faults, []);
        let why = "NotCovered(floating-point pragma)".to_owned();
        assert_eq!(report.masked.into_iter().collect::<Vec<_>>(), [(why, 2)]);
    }
}
