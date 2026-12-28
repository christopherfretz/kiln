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
    /// start (spec/ast.md §25.8).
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
}
