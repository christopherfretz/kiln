//! Declarator fragments for end-of-TU redeclaration lookup.

use kiln_ast::Ast;
use kiln_ast::ids::DeclId;
use kiln_ast::types::{ExcSpec, TemplateArg};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Punct;
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::declspec::{Chunk, Declarator, DeclaratorContext, DefaultArg, SpecialName};
use kiln_sema::target::Target;
use kiln_snap::{Reader, Writer};
use kiln_source::SourceManager;

use crate::{ParseOptions, Parser, TokenSource, configure, literal_options};

pub use kiln_sema::designator::{DesignatorError, DesignatorOptions};

/// Looks up a C++ declarator fragment against a finished translation unit.
///
/// Declarations in the result are first declarations in `ast`. Lexing,
/// parameter type formation and template matching run on private copies of
/// `ast` and `sm`. A query does not append declarations, files, diagnostics
/// or symbols to the original unit.
///
/// # Errors
///
/// See [`DesignatorError`].
pub fn designator_lookup(
    ast: &Ast,
    sm: &SourceManager,
    target: &Target,
    parse_options: &ParseOptions,
    text: &str,
    options: DesignatorOptions,
) -> Result<Vec<DeclId>, DesignatorError> {
    if parse_options.c.is_some() {
        return Err(DesignatorError::InvalidDesignator);
    }
    let original_len = ast.decls.len();
    let mut writer = Writer::new();
    writer.put(sm);
    writer.put(ast);
    let bytes = writer.into_bytes();
    let mut reader = Reader::new(&bytes);
    let sm: SourceManager = reader.get().map_err(|_| DesignatorError::ScratchSetup)?;
    let ast: Ast = reader.get().map_err(|_| DesignatorError::ScratchSetup)?;
    let symbols = ast.symbols_arc();
    let file = sm
        .add_virtual("<designator>", format!("{text}\n"))
        .map_err(|_| DesignatorError::ScratchSetup)?;
    let diag_options =
        DiagOptions { clang_compat: parse_options.clang_compat, ..Default::default() };
    let diags = DiagEngine::new(&sm, &diag_options, MemorySink::new());
    let mut pp_options = PpOptions::new(parse_options.std);
    pp_options.char8 = parse_options.char8;
    pp_options.gnu = parse_options.gnu;
    pp_options.clang19_escapes = parse_options.clang_compat < 22;
    pp_options.reflection = parse_options.reflection;
    let pp = Preprocessor::new(&sm, &diags, &symbols, pp_options);
    let src =
        TokenSource::from_fragment(pp, &diags, file).ok_or(DesignatorError::InvalidDesignator)?;
    let mut sema = Sema::for_designator(ast, &diags, target.clone());
    let opts = ParseOptions {
        written_refs: false,
        written_ref_keys: false,
        written_ref_marks: false,
        verify_written_refs: false,
        decl_extents: false,
        clause_extents: false,
        decl_order_verify: false,
        ..parse_options.clone()
    };
    configure(&mut sema, &opts);
    let mut parser = Parser::new(sema, src, literal_options(&opts, target));
    let (d, arguments) = parser.parse_designator()?;
    if diags.error_count() != 0 {
        return Err(DesignatorError::InvalidDesignator);
    }
    parser.s.resolve_designator(&d, arguments.as_deref(), original_len, options)
}

impl Parser<'_, '_> {
    fn parse_designator(
        &mut self,
    ) -> Result<(Declarator, Option<Vec<TemplateArg>>), DesignatorError> {
        let mut d = Declarator::new(DeclaratorContext::File, self.loc());
        let saved = self.s.set_entering_context(true);
        let qualifier = self.parse_nested_name_nns();
        self.s.set_entering_context(saved);
        let q = qualifier
            .map_err(|()| DesignatorError::InvalidQualifier)?
            .ok_or(DesignatorError::InvalidDesignator)?;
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
