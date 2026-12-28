//! Run-time type identification: `typeid` ([expr.typeid]; spec/sema.md
//! §5.6). Kiln checks and builds the expression; codegen and the Oven
//! evaluate an operand that is a glvalue of polymorphic class type.

use kiln_ast::decl::{DeclKind, DefinitionBits};
use kiln_ast::expr::{CastKind, ExprKind, TypeidOperand};
use kiln_ast::types::{Nns, Quals, TagKeyword, TypeFlags, TypeKind};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;
use crate::conv;
use crate::lookup::LookupKind;

impl Sema<'_, '_> {
    /// The class `std::type_info` ([type.info]), clang's
    /// `CXXTypeInfoDecl`: a class named `type_info` in the global
    /// namespace `std`, if both are declared.
    fn std_type_info(&self) -> Option<(DeclId, DeclId)> {
        let tu = self.ast.tu;
        let std = self.intern("std");
        let ns = self
            .lookup_in(tu, std, LookupKind::Nested)
            .single()
            .filter(|&d| self.ast.decls.get(d).kind() == DeclKind::Namespace)?;
        let name = self.intern("type_info");
        let d = self.lookup_qualified(ns, name, LookupKind::Tag).single()?;
        self.ast.types.as_record(self.tag_type(d)).map(|_| (ns, d))
    }

    /// `typeid ( type-id )` (`operand` is `Err(type)`) or
    /// `typeid ( expression )` (`Ok(e)`, parsed as an unevaluated operand)
    /// ([expr.typeid]): an lvalue of type `const std::type_info`.
    ///
    /// - `std::type_info` must have been declared ([expr.typeid]/7; clang's
    ///   `err_need_header_before_typeid`), and RTTI enabled;
    /// - references and top-level cv-qualifiers are ignored
    ///   ([expr.typeid]/4,5); a cv-qualified expression operand gets a
    ///   `NoOp` cast to its unqualified type, as clang;
    /// - a class type must be complete ([expr.typeid]/4; clang's
    ///   `err_incomplete_typeid` at the `typeid` keyword).
    ///
    /// An expression operand is evaluated only if it is a glvalue of
    /// polymorphic class type ([expr.typeid]/3). It was parsed as an
    /// unevaluated operand, as clang's; an evaluated one is then made
    /// potentially evaluated ([`Sema::mark_operand_evaluated`]).
    pub fn act_on_typeid(
        &mut self,
        operand: Result<ExprId, QualType>,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        self.act_on_typeid_with_place(operand, loc, rparen, None)
    }

    /// [`Self::act_on_typeid`] with an explicit selection performer for
    /// type-headed `typeid(T)` (`None` emits an on-demand `TypeQuery` row).
    pub fn act_on_typeid_with_place(
        &mut self,
        operand: Result<ExprId, QualType>,
        loc: Loc,
        rparen: Loc,
        performer: Option<crate::performer::Performer>,
    ) -> ExprId {
        let expr_form = operand.is_ok();
        if !expr_form && performer.is_some() {
            return self.with_collected_selection_place(performer, |s| {
                s.build_typeid(operand, loc, rparen)
            });
        }
        let collecting = self.push_attempt_collector();
        let res = self.with_selection_place(None, |s| s.build_typeid(operand, loc, rparen));
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                self.finish_token_less_site_attempts(
                    loc,
                    kiln_ast::written_refs::TokenLessRole::TypeQuery,
                    attempts,
                );
            }
        }
        res
    }

    fn build_typeid(&mut self, operand: Result<ExprId, QualType>, loc: Loc, rparen: Loc) -> ExprId {
        let operand = match operand {
            Ok(e) => Ok(self.resolve_single_overload_candidate(e)),
            Err(t) => Err(t),
        };
        // A polymorphic operand's dynamic type is a variable
        // initialization's read (WP-5058).
        self.note_var_init_type_read(match operand {
            Ok(e) => self.ast.exprs.get(e).ty(),
            Err(t) => t,
        });
        let kids: Vec<ExprId> = operand.ok().into_iter().collect();
        let Some((std, info)) = self.std_type_info() else {
            self.error(DiagId::sema_need_header_before_typeid, loc);
            return self.recover_err(&kids, loc);
        };
        if !self.rtti {
            self.error(DiagId::sema_typeid_no_rtti, loc);
            return self.recover_err(&kids, loc);
        }
        // [over.over]/1, [expr.ref]/7.3.2: an unresolved overload set,
        // objectless member, or bound member function operand cannot
        // appear without a target (clang's `CheckPlaceholderExpr` in
        // `BuildCXXTypeId`; WP-4831).
        if operand.is_ok_and(|e| {
            self.is_err_expr(e) || self.reject_objectless_method(e) || self.check_overload_use(e)
        }) {
            return self.recover_err(&kids, loc);
        }
        if let Ok(e) = operand {
            let skip_std_tid = self.ovl.template_id_refs.contains_key(&self.ignore_parens(e))
                && self.is_non_addressable_std_fn_ref(e);
            if !skip_std_tid && self.check_builtin_fn_use(e) {
                return self.recover_err(&kids, loc);
            }
        }
        let written = match operand {
            Ok(e) => self.ety(e),
            Err(t) => self.non_reference(t),
        };
        if written == QualType::ERROR {
            return self.recover_err(&kids, loc);
        }
        // The cv-qualifiers of an array type are its element type's
        // ([basic.type.qualifier]/3), so they are top-level too:
        // `typeid(S volatile[3][4])` names `S[3][4]` (clang
        // `getUnqualifiedArrayType` in `BuildCXXTypeId` and
        // `CXXTypeidExpr::getTypeOperand`).
        let unqual = if self.ast.types.is_array(written) {
            self.ast.types.unqualified(written)
        } else {
            conv::strip_cv(self, written)
        };
        if (operand.is_err() && self.is_incomplete_dependent_record(unqual))
            || self.ast.types.as_record(unqual).is_some() && !self.require_complete(unqual, loc)
        {
            let msg = self.diag(DiagId::sema_typeid_incomplete, loc).arg(self.ty_arg(unqual));
            self.emit(self.incomplete_note(msg, unqual));
            return self.recover_err(&kids, loc);
        }
        // A VLA has no `type_info` (clang `BuildCXXTypeId`,
        // `err_variably_modified_typeid`, of the type or the operand's).
        if self.ast.types.qflags(unqual).contains(TypeFlags::VARIABLY_MODIFIED) {
            let msg =
                self.diag(DiagId::sema_typeid_variably_modified, loc).arg(self.ty_arg(unqual));
            self.emit(msg);
            return self.recover_err(&kids, loc);
        }
        // [expr.typeid]/3: a glvalue of polymorphic class type is
        // evaluated (WP-078a).
        let evaluated = operand.is_ok_and(|e| self.is_polymorphic_glvalue(e));
        if let Ok(e) = operand
            && !evaluated
        {
            self.check_unevaluated_side_effects(e);
            self.drop_typeid_invocations(e);
        }
        if let Ok(e) = operand
            && evaluated
        {
            self.check_typeid_side_effects(e);
            self.mark_operand_evaluated(e);
        }
        let operand = match operand {
            Ok(e) if !self.ast.types.effective_quals(written).is_empty() => {
                let vk = self.ast.exprs.get(e).value_category();
                TypeidOperand::Expr(conv::raw_cast(self, CastKind::NoOp, e, unqual, vk, None))
            }
            Ok(e) => TypeidOperand::Expr(e),
            // A non-dependent array type operand is stored without its
            // element cv, so codegen, the mangler and the constant
            // evaluator all see the type `typeid` names; a dependent one
            // keeps its spelling until instantiation.
            Err(t)
                if unqual != written
                    && self.ast.types.is_array(written)
                    && !self.ast.types.is_dependent(t) =>
            {
                TypeidOperand::Type(unqual)
            }
            Err(t) => TypeidOperand::Type(t),
        };
        // clang's type is the bare `RecordType`, printed with its scope:
        // kiln spells that `std::type_info` (spec/types.md §15 R4).
        let rec = self.ast.types.canonical(self.tag_type(info));
        let nns = self.ast.types.nns(Nns::Namespace { prefix: None, ns: self.ast.first(std) });
        let named = self.ast.types.elaborated(TagKeyword::None, Some(nns), rec);
        let ty = self.ast.types.qualify(named, Quals::CONST);
        self.builder().typeid_expr(operand, evaluated, ty, loc, rparen)
    }

    /// Whether the type-id operand `t` (cv-unqualified, not a reference)
    /// names a dependent class that has no definition yet and is neither
    /// a class template's pattern nor one of its specializations: a
    /// local class or a member class of the current instantiation that
    /// is only declared. clang diagnoses such an operand where the
    /// template is defined, before any instantiation, because its
    /// `RequireCompleteType` looks at the record itself, not at whether
    /// the type is dependent (`BuildCXXTypeId`; spec/sema.md §5.6). An
    /// injected-class-name or a template-id is not a plain record type
    /// to clang and waits for instantiation. GCC 16.1 diagnoses at
    /// instantiation only; kiln follows clang (WP-884).
    fn is_incomplete_dependent_record(&self, t: QualType) -> bool {
        let types = &self.ast.types;
        if !types.is_dependent(t) || types.canonical_node(t).kind() != TypeKind::Record {
            return false;
        }
        let Some(r) = types.as_record(t) else { return false };
        self.ast.definition(r).is_none()
            && self.ast.described_template(r).is_none()
            && self.ast.spec_info(r).is_none()
    }

    /// The operand `e` of `typeid`, parsed (or substituted) as an
    /// unevaluated operand, turned out to be a glvalue of polymorphic
    /// class type, or that of `sizeof` of variably modified type (a GNU
    /// extension): it is potentially evaluated ([expr.typeid]/3), so
    /// what it names is odr-used ([basic.def.odr]/4-5) and its
    /// temporaries belong to the enclosing full-expression. clang
    /// re-transforms the operand (`TransformToPotentiallyEvaluated`);
    /// kiln keeps the nodes: its names outside nested unevaluated
    /// operands and lambda bodies lose `non_odr_use_unevaluated`, a
    /// variable that may be usable in constant expressions is named again
    /// ([`Sema::note_var_referenced`]: the operand's own context needed
    /// only its declaration, WP-5599), and
    /// then the operand is marked as a template instantiation marks an
    /// expression it shares with its pattern
    /// ([`Sema::mark_shared_operand_referenced`],
    /// [`Sema::note_shared_temporaries`]): the functions it calls are
    /// defined or instantiated, and its variables decided at the end of
    /// the full-expression, where an odr-used one that no other name
    /// requested is instantiated
    /// ([`Sema::var_definition_not_requested`]; WP-1322: a member
    /// `operator*` used in `typeid(*p)` was never instantiated). In a
    /// dependent definition both wait for the instantiation. In a
    /// variable template initializer the reference is made where written
    /// ([`Sema::in_dependent_definition`], WP-5674). A `typeid`
    /// that is itself in an unevaluated operand evaluates nothing, and its
    /// names keep the flag: a constraint's are needed when its satisfaction is decided
    /// ([`Sema::mark_shared_expr_referenced`]), and those of a `typeid`
    /// around it when that one turns out to be evaluated.
    pub(crate) fn mark_operand_evaluated(&mut self, e: ExprId) {
        if !self.in_unevaluated() {
            self.name_typeid_operand_again(e);
        }
        self.mark_shared_operand_referenced(e);
        self.note_shared_temporaries(e);
    }

    /// The variables of the operand `e` of a `typeid` that may be usable in
    /// constant expressions are named again, in the context of the `typeid`
    /// ([`Sema::mark_operand_evaluated`]). If that is evaluated, the
    /// operand's names lose `non_odr_use_unevaluated`. Only these: the value
    /// of a constant can be needed before the full-expression ends (a
    /// reference that names another variable, an index), so it is
    /// instantiated here, also in a template definition. Any other variable
    /// is needed only if it is odr-used, which the end of the
    /// full-expression decides: a name in a default argument or a default
    /// member initializer then waits for its use, as clang has it, and
    /// instantiating it here would reject those programs.
    pub(crate) fn name_typeid_operand_again(&mut self, e: ExprId) {
        let unevaluated = self.in_unevaluated();
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr
                | ExprKind::RequiresExpr
                | ExprKind::ConceptSpecializationExpr
                | ExprKind::LambdaExpr => continue,
                ExprKind::CXXTypeidExpr if !self.ast.exprs.typeid_potentially_evaluated(x) => {
                    continue;
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = self.ast.exprs.decl(x);
                    if (unevaluated || self.ast.exprs.clear_unevaluated_non_odr_use(x))
                        && self.kind_of(d) == DeclKind::Var
                        && self.might_be_constant_var(d)
                    {
                        self.note_var_referenced(d, self.eloc(x));
                    }
                }
                _ => {}
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
    }

    /// Whether `e` is a glvalue of (possibly cv-qualified) polymorphic
    /// class type: the operand of `typeid` that is evaluated
    /// ([expr.typeid]/3).
    pub(crate) fn is_polymorphic_glvalue(&self, e: ExprId) -> bool {
        let x = self.ast.exprs.get(e);
        x.value_category().is_glvalue()
            && self
                .ast
                .types
                .as_record(x.ty())
                .and_then(|r| self.ast.definition(r))
                .and_then(|d| self.ast.decls.record(d))
                .is_some_and(|r| r.defn.contains(DefinitionBits::POLYMORPHIC))
    }
}
