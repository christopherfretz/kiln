//! Declarator fragments for end-of-TU redeclaration lookup.

use kiln_ast::ids::DeclId;
use kiln_ast::types::{ExcSpec, TemplateArg};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Punct;
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::declspec::{Chunk, Declarator, DeclaratorContext, DefaultArg, SpecialName};
use kiln_sema::designator::track_designator_expansion;
use kiln_sema::target::Target;
use kiln_sema::{FinishedSema, Oven, Sema};
use kiln_snap::{Reader, Writer};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;
use std::sync::Arc;

use crate::{ConstexprLimits, ParseOptions, Parser, TokenSource, literal_options, new_sema};

pub use kiln_sema::designator::{DesignatorError, DesignatorOptions};

/// A private parser reused for designator queries against one finished unit.
pub struct DesignatorSession<'a, 'sm> {
    sema: Option<Sema<'a, 'sm>>,
    snapshot: &'a [u8],
    reader: Reader<'a>,
    diags: &'a DiagEngine<'sm>,
    symbols: &'sm Arc<Interner>,
    target: &'a Target,
    opts: &'a ParseOptions,
    original_len: usize,
}

impl std::fmt::Debug for DesignatorSession<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesignatorSession")
            .field("original_declarations", &self.original_len)
            .finish_non_exhaustive()
    }
}

impl<'a, 'sm> DesignatorSession<'a, 'sm> {
    /// Resolves one qualified declarator-id against the original unit.
    ///
    /// # Errors
    /// See [`DesignatorError`].
    pub fn lookup(
        &mut self,
        text: &str,
        options: DesignatorOptions,
    ) -> Result<Vec<DeclId>, DesignatorError> {
        if self.diags.has_fatal() {
            return with_scratch(
                self.snapshot,
                self.target,
                self.opts,
                self.original_len,
                |copy| copy.lookup(text, options),
            )?;
        }
        let src = self.tokens(text)?;
        self.lookup_tokens(src, options)
    }

    fn tokens(&self, text: &str) -> Result<TokenSource<'a, 'sm>, DesignatorError> {
        let sm = self.diags.sm();
        let file = sm
            .add_virtual("<designator>", format!("{text}\n"))
            .map_err(|_| DesignatorError::ScratchSetup)?;
        let mut pp_options = PpOptions::new(self.opts.std);
        pp_options.char8 = self.opts.char8;
        pp_options.gnu = self.opts.gnu;
        pp_options.clang19_escapes = self.opts.clang_compat < 22;
        pp_options.reflection = self.opts.reflection;
        let pp = Preprocessor::new(sm, self.diags, self.symbols, pp_options);
        TokenSource::from_fragment(pp, self.diags, file).ok_or(DesignatorError::InvalidDesignator)
    }

    fn lookup_tokens(
        &mut self,
        src: TokenSource<'a, 'sm>,
        options: DesignatorOptions,
    ) -> Result<Vec<DeclId>, DesignatorError> {
        // A declaration, including an elaborated type in a malformed
        // fragment, can affect later lookup even if the query fails.
        let can_declare = src.fragment_may_declare();
        let sema = match self.sema.take() {
            Some(sema) => sema,
            None => self.restore()?,
        };
        let lookup_generation = sema.ast.lookup.generation();
        let first_expr = sema.ast.exprs.len() + 1;
        let mut parser = Parser::new(sema, src, literal_options(self.opts, self.target));
        self.diags.hold();
        let (result, expanded) = track_designator_expansion(|| {
            let result = parser.parse_designator(first_expr).and_then(|(d, args)| {
                if self.diags.error_count() != 0 {
                    return Err(DesignatorError::InvalidDesignator);
                }
                parser.s.resolve_designator(&d, args.as_deref(), self.original_len, options)
            });
            if parser.s.diagnose_designator_members(first_expr)
                && matches!(result, Ok(_) | Err(DesignatorError::NotFound))
            {
                return Err(DesignatorError::InvalidDesignator);
            }
            result
        });
        // A parse or semantic error can leave deferred diagnostics in
        // Sema, for example a non-static member reference in a failed
        // template argument. They belong only to this fragment.
        let invalid = self.diags.error_count() != 0
            || matches!(
                result,
                Err(DesignatorError::InvalidDesignator | DesignatorError::InvalidQualifier)
            );
        for i in 0..self.diags.held_len() {
            self.diags.drop_held(i);
        }
        self.diags.release();
        // An instantiation can add declarations to a previously entered
        // scope, for example a friend definition. Keep only the result IDs.
        if !invalid
            && !can_declare
            && !expanded
            && parser.s.ast.lookup.generation() == lookup_generation
            && !self.diags.has_fatal()
            && parser.s.designator_at_rest()
        {
            self.sema = Some(parser.s);
        }
        result
    }

    fn restore(&mut self) -> Result<Sema<'a, 'sm>, DesignatorError> {
        let mut sema = new_sema(
            Arc::clone(self.symbols),
            self.diags,
            self.target.clone(),
            self.opts,
            ConstexprLimits::default(),
        );
        self.reader
            .replay(|reader| sema.snap_restore(reader))
            .map_err(|_| DesignatorError::ScratchSetup)?;
        Ok(sema)
    }
}

/// Clones the finished unit and invokes `f` with a private query session.
///
/// # Errors
/// The state cannot be copied, or the input unit is C.
pub fn with_designator_session<R>(
    ast: &kiln_ast::Ast,
    oven: &Oven,
    sema: &FinishedSema<'_, '_>,
    sm: &SourceManager,
    target: &Target,
    parse_options: &ParseOptions,
    f: impl FnOnce(&mut DesignatorSession<'_, '_>) -> R,
) -> Result<R, DesignatorError> {
    if parse_options.c.is_some() {
        return Err(DesignatorError::InvalidDesignator);
    }
    let mut writer = Writer::new();
    writer.put(sm);
    writer.put(&ast.symbols_arc());
    sema.snap_put(ast, oven, &mut writer).map_err(|_| DesignatorError::ScratchSetup)?;
    let opts = ParseOptions {
        written_refs: false,
        written_ref_keys: false,
        written_ref_marks: false,
        verify_written_refs: false,
        verify_odr_uses: false,
        decl_extents: false,
        clause_extents: false,
        decl_order_verify: false,
        verify_lexical_lists: false,
        verify_held_vars: false,
        ..parse_options.clone()
    };
    with_scratch(&writer.into_bytes(), target, &opts, ast.decls.len(), f)
}

fn with_scratch<R>(
    snapshot: &[u8],
    target: &Target,
    opts: &ParseOptions,
    original_len: usize,
    f: impl FnOnce(&mut DesignatorSession<'_, '_>) -> R,
) -> Result<R, DesignatorError> {
    let mut reader = Reader::new(snapshot);
    let sm: SourceManager = reader.get().map_err(|_| DesignatorError::ScratchSetup)?;
    let symbols: Arc<Interner> = reader.get().map_err(|_| DesignatorError::ScratchSetup)?;
    let diag_options =
        DiagOptions { clang_compat: opts.clang_compat, error_limit: 0, ..Default::default() };
    let diags = DiagEngine::new(&sm, &diag_options, MemorySink::new());
    let mut session = DesignatorSession {
        sema: None,
        snapshot,
        reader,
        diags: &diags,
        symbols: &symbols,
        target,
        opts,
        original_len,
    };
    session.sema = Some(session.restore()?);
    Ok(f(&mut session))
}

impl Parser<'_, '_> {
    fn parse_designator(
        &mut self,
        first_expr: usize,
    ) -> Result<(Declarator, Option<Vec<TemplateArg>>), DesignatorError> {
        let mut d = Declarator::new(DeclaratorContext::File, self.loc());
        self.reject_declarative_splice_scope(&mut d);
        if d.invalid || self.decltype_scope_end(self.pos()).is_some() {
            return Err(DesignatorError::InvalidDesignator);
        }
        let saved = self.s.set_entering_context(true);
        let qualifier = self.parse_nested_name_nns();
        self.s.set_entering_context(saved);
        // A default template argument can defer a member diagnostic
        // until after the parser has formed the qualifier.
        let invalid_member = self.s.diagnose_designator_members(first_expr);
        let q = qualifier
            .map_err(|()| DesignatorError::InvalidQualifier)?
            .ok_or(DesignatorError::InvalidDesignator)?;
        if invalid_member {
            return Err(DesignatorError::InvalidQualifier);
        }
        d.qualifier = Some(q.ctx);
        d.qualifier_nns = Some(q.nns);

        if self.at_kw(crate::keywords::Kw::Template) {
            self.bump();
            d.template_kw = true;
        }
        let special = self.at(Punct::Tilde) || self.at_kw(crate::keywords::Kw::Operator);
        let mut entered = 0;
        if special {
            entered = self.s.act_on_enter_declarator_suffix_scope(&d);
            self.parse_special_declarator_id(&mut d);
        } else if let Some(name) = self.ident() {
            let loc = self.bump().span.lo;
            let class = self.s.ast.decls.get(q.ctx);
            if kiln_ast::assoc::is_class_kind(class.kind()) && class.name().as_ident() == Some(name)
            {
                d.special = Some((SpecialName::Constructor(name), loc));
            } else {
                d.name = Some((name, loc));
            }
        } else {
            return Err(DesignatorError::InvalidDesignator);
        }
        let parsed = self.parse_designator_clause(&mut d, special, &mut entered);
        self.s.act_on_exit_declarator_scope_for(entered, &mut d);
        parsed.map(|args| (d, args))
    }

    fn parse_designator_clause(
        &mut self,
        d: &mut Declarator,
        special: bool,
        entered: &mut usize,
    ) -> Result<Option<Vec<TemplateArg>>, DesignatorError> {
        let mut arguments = None;
        if self.at(Punct::Less)
            && (d.name.is_some() || matches!(d.special, Some((SpecialName::Operator(_), _))))
        {
            let (args, _, _) =
                self.parse_template_arg_list().ok_or(DesignatorError::InvalidDesignator)?;
            arguments = Some(args);
        }
        if d.template_kw && arguments.is_none() {
            return Err(DesignatorError::InvalidDesignator);
        }
        if !special {
            *entered = self.s.act_on_enter_declarator_suffix_scope(d);
        }
        if self.at(Punct::LParen) {
            self.parse_function_suffix(d, false);
        }
        let valid_clause = match d.chunks.as_slice() {
            [] => true,
            [Chunk::Function { params, exc: ExcSpec::None, trailing: None, .. }] => {
                params.iter().all(|p| !p.invalid && p.default_arg == DefaultArg::None)
            }
            _ => false,
        };
        if d.invalid || !valid_clause || !self.at_eof() {
            return Err(DesignatorError::InvalidDesignator);
        }
        Ok(arguments)
    }
}
