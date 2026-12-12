//! Non-type template parameters of class and reference type
//! ([temp.param]/6-7, [temp.arg.nontype]; spec/sema-templates.md §6.10):
//! the structural-type check of a parameter's type, and the template
//! parameter objects ([temp.param]/8) class-type arguments designate.

use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::decl::{Access, DeclFlags, DeclKind, DefinitionBits, VarStorage};
use kiln_ast::expr::{
    CastKind, CharKind, ExprFlags, ExprKind, NonOdrUse, Radix, UnaryOp, ValueCategory,
};
use kiln_ast::types::{BuiltinType, Quals, TemplateArg, TypeView};
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_oven::{EvalContext, EvalFailure, FailKind, Note};
use kiln_source::Loc;

use crate::Sema;
use crate::init::Initializer;
use crate::overload::{Ics, IcsOptions};

/// Recursion bound for the explanation walk (a class cannot contain
/// itself, but a broken one may refer to itself through errors).
const MAX_DEPTH: usize = 256;

impl Sema<'_, '_> {
    /// Checks the type of a non-type template parameter at `loc` (clang
    /// `CheckNonTypeTemplateParameterType`): it must be a structural
    /// type ([temp.param]/6), so a class must be literal with only
    /// public, non-mutable bases and members of structural type
    /// ([temp.param]/7). Dependent and placeholder types are checked
    /// when substituted or deduced. False after a diagnostic.
    pub(crate) fn check_nttp_type(&mut self, ty: QualType, loc: Loc) -> bool {
        self.check_nttp_type_noting(ty, loc, None)
    }

    /// [`Self::check_nttp_type`] whose diagnostic ends with "template
    /// parameter is declared here" at `param` (clang
    /// `NoteTemplateParameterLocation` after checking a deduced type).
    pub(crate) fn check_nttp_type_noting(
        &mut self,
        ty: QualType,
        loc: Loc,
        param: Option<Loc>,
    ) -> bool {
        let here = |d: Diag| match param {
            Some(l) => d.note(DiagId::note_template_param_here, kiln_source::Span::empty(l)),
            None => d,
        };
        if self.is_error_type(ty) || self.is_dependent_type(ty) {
            return true;
        }
        let t = &self.ast.types;
        if matches!(t.canonical_view(ty), TypeView::RValueRef(_)) {
            let d = self.diag(DiagId::sema_nttp_rvalue_ref, loc).arg(self.ty_arg(ty));
            self.emit(here(d));
            return false;
        }
        // `void` is incomplete and `_Atomic` types are not scalar
        // ([temp.param]/4; clang `CheckNonTypeTemplateParameterType`), in
        // every language mode.
        if t.is_void(ty) {
            let d = self.diag(DiagId::sema_nttp_incomplete, loc).arg(self.ty_arg(ty));
            self.emit(here(d));
            return false;
        }
        if matches!(t.canonical_view(ty), TypeView::Atomic(_)) {
            let d = self.diag(DiagId::sema_nttp_bad_type, loc).arg(self.ty_arg(ty));
            self.emit(here(d));
            return false;
        }
        let pre20 = self.std < kiln_lex::Std::Cxx20;
        // [temp.param]/4 (C++17): a floating-point type is structural
        // only from C++20 on (clang `err_template_nontype_parm_bad_
        // structural_type`), and so are the extension scalars clang
        // admits with it (`_Complex float`, `_Complex int`, vectors).
        let ext_scalar =
            matches!(t.canonical_view(ty), TypeView::Complex(_) | TypeView::Vector { .. });
        if pre20 && (t.is_floating(ty) || ext_scalar) {
            let d = self.diag(DiagId::sema_nttp_bad_type_before_cxx20, loc).arg(self.ty_arg(ty));
            self.emit(here(d));
            return false;
        }
        let Some(r) = t.as_record(ty) else { return true };
        // clang `RequireStructuralType`: the type must be complete
        // ([temp.param]/6 via [basic.types.general]/5), in every language
        // mode, also when substituted.
        if !self.require_complete(ty, loc) {
            let d = self.diag(DiagId::sema_nttp_incomplete, loc).arg(self.ty_arg(ty));
            let d = self.incomplete_note(d, ty);
            self.emit(here(d));
            return false;
        }
        let Some(def) = self.ast.definition(r) else { return true };
        let bits = self.record_bits(def);
        if !bits.contains(DefinitionBits::COMPLETE) {
            return true;
        }
        // Before C++20 no class type is allowed: a structural one "before
        // C++20", any other plainly (clang `RequireStructuralType`'s
        // `err_template_nontype_parm_bad_type`).
        if pre20 {
            let id = if bits.contains(DefinitionBits::LITERAL) && self.is_structural(ty) {
                DiagId::sema_nttp_bad_type_before_cxx20
            } else {
                DiagId::sema_nttp_bad_type
            };
            let d = self.diag(id, loc).arg(self.ty_arg(ty));
            self.emit(here(d));
            return false;
        }
        if !bits.contains(DefinitionBits::LITERAL) {
            let d = self.diag(DiagId::sema_nttp_non_literal, loc).arg(self.ty_arg(ty));
            let d = self.with_non_literal_notes(d, ty);
            self.emit(here(d));
            return false;
        }
        if self.is_structural(ty) {
            return true;
        }
        let mut d = self.diag(DiagId::sema_nttp_not_structural, loc).arg(self.ty_arg(ty));
        for n in self.not_structural_notes(ty) {
            d = d.with_note(n);
        }
        self.emit(here(d));
        false
    }

    pub(crate) fn record_bits(&self, def: DeclId) -> DefinitionBits {
        self.ast.decls.record(def).map(|x| x.defn).unwrap_or_default()
    }

    /// Whether `ty` is a structural type ([temp.param]/7), as clang's
    /// `Type::isStructuralType`, recomputed for classes so a member of
    /// rvalue reference type counts (the `STRUCTURAL` bit misses it).
    pub(crate) fn is_structural(&self, ty: QualType) -> bool {
        self.is_structural_at(ty, 0)
    }

    fn is_structural_at(&self, ty: QualType, depth: usize) -> bool {
        let q = self.base_element(ty);
        let t = &self.ast.types;
        let Some(def) = t.as_record(q).and_then(|r| self.ast.definition(r)) else {
            // An `_Atomic` subobject is not structural (clang: not a
            // scalar of structural type, [temp.param]/7).
            return !matches!(t.canonical_view(q), TypeView::RValueRef(_) | TypeView::Atomic(_));
        };
        let b = self.record_bits(def);
        if !b.contains(DefinitionBits::LITERAL) || !b.contains(DefinitionBits::STRUCTURAL) {
            return false;
        }
        if depth >= MAX_DEPTH {
            return true;
        }
        self.fields_in(def)
            .into_iter()
            .all(|f| self.ast.decls.get(f).ty().is_none_or(|q| self.is_structural_at(q, depth + 1)))
            && self
                .ast
                .decls
                .bases(def, &self.ast.lists)
                .all(|b| self.is_structural_at(b.ty, depth + 1))
    }

    fn fields_in(&self, def: DeclId) -> Vec<DeclId> {
        self.ast.members(def).filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field).collect()
    }

    /// clang's drill-down into why class type `ty` is not structural
    /// (`RequireStructuralType`): a local reason (a non-public or mutable
    /// member, an rvalue reference member, a non-public base) ends the
    /// walk, else the first non-structural subobject is named and the
    /// walk continues into its type.
    pub(crate) fn not_structural_notes(&self, ty: QualType) -> Vec<Diag> {
        let mut notes = Vec::new();
        let mut ty = ty;
        for _ in 0..MAX_DEPTH {
            let t = &self.ast.types;
            let Some(def) = t.as_record(ty).and_then(|r| self.ast.definition(r)) else { break };
            let shown = self.ty_arg(ty);
            let fields = self.fields_in(def);
            for &f in &fields {
                let n = *self.ast.decls.get(f);
                let note = if n.misc().access() != Access::Public {
                    Some(
                        self.diag(DiagId::note_not_structural_non_public, n.loc())
                            .arg(&shown)
                            .arg(0u8),
                    )
                } else if self.ast.decls.field(f).is_some_and(kiln_ast::decl::FieldData::is_mutable)
                {
                    Some(self.diag(DiagId::note_not_structural_mutable_field, n.loc()).arg(&shown))
                } else if n.ty().is_some_and(|q| {
                    matches!(self.ast.types.canonical_view(q), TypeView::RValueRef(_))
                }) {
                    Some(
                        self.diag(DiagId::note_not_structural_rvalue_ref_field, n.loc())
                            .arg(&shown),
                    )
                } else {
                    None
                };
                if let Some(note) = note {
                    notes.push(note);
                    return notes;
                }
            }
            let bases: Vec<_> = self.ast.decls.bases(def, &self.ast.lists).copied().collect();
            for b in &bases {
                if self.base_access(def, b.access) != Access::Public {
                    notes.push(
                        self.diag(DiagId::note_not_structural_non_public, b.loc)
                            .arg(&shown)
                            .arg(1u8),
                    );
                    return notes;
                }
            }
            let sub = fields
                .iter()
                .find_map(|&f| {
                    let n = self.ast.decls.get(f);
                    let q = self.base_element(n.ty()?);
                    (!self.is_structural(q)).then_some((n.loc(), q, 0u8))
                })
                .or_else(|| {
                    bases
                        .iter()
                        .find_map(|b| (!self.is_structural(b.ty)).then_some((b.loc, b.ty, 1u8)))
                });
            let Some((at, q, kind)) = sub else { break };
            notes.push(
                self.diag(DiagId::note_not_structural_subobject, at)
                    .arg(&shown)
                    .arg(kind)
                    .arg(self.ty_arg(q)),
            );
            ty = q;
        }
        notes
    }

    /// A template argument `e` for a non-type parameter of class type
    /// `pty` ([temp.arg.nontype]/2): a `const T` copy-initialized from
    /// `e` as a converted constant expression, evaluated to a frozen
    /// aggregate value whose template parameter object is created here
    /// ([temp.param]/8: one object per type and value).
    pub(crate) fn convert_class_nttp_arg(
        &mut self,
        pty: QualType,
        e: ExprId,
        at: Loc,
    ) -> Result<TemplateArg, ()> {
        if !self.check_nttp_type(pty, at) {
            return Err(());
        }
        let canon = self.ast.types.canonical(pty);
        let canon = crate::conv::strip_cv(self, canon);
        let cty = self.ast.types.qualify(canon, Quals::CONST);
        let was_overload =
            self.ast.exprs.get(e).ty() == QualType::OVERLOAD || self.overload_set_of(e).is_some();
        let c = self.perform_init(cty, Initializer::Expr(e), at, false);
        if self.is_err_expr(c) || self.has_errors_in(c) {
            return Err(());
        }
        let init_c = c;
        // An odr-use of a by-copy capture here reads the captured
        // variable, as in a scalar argument (`templ/args.rs`, WP-1622):
        // `I<v[K]>` with `operator[]` returning a reference into a
        // `constexpr` local of class type, in a generic lambda's body
        // (WP-1717; clang 22 and GCC 16.1 accept).
        let outer = std::mem::replace(&mut self.capture_reads_variable, true);
        let c = self.act_on_constant_full_expr(c);
        self.capture_reads_variable = outer;
        match self.eval_const(c, EvalContext::converted(at)) {
            // [temp.arg.nontype]/6 for each pointer and reference
            // subobject of the value.
            Ok(v) if self.invalid_template_arg_base(v, false, at) => Err(()),
            Ok(v) => {
                if was_overload {
                    let mut rw = init_c;
                    for _ in 0..MAX_DEPTH {
                        match self.ast.exprs.get(rw).kind() {
                            ExprKind::ImplicitCastExpr
                            | ExprKind::ExprWithCleanups
                            | ExprKind::MaterializeTemporaryExpr
                            | ExprKind::ConstantExpr => {
                                rw = self.ast.exprs.operand(rw);
                            }
                            ExprKind::CXXConstructExpr => {
                                let args = self.ast.exprs.children(rw, &self.ast.lists);
                                if args.len() == 1 {
                                    rw = args[0];
                                } else {
                                    break;
                                }
                            }
                            _ => break,
                        }
                    }
                    self.note_resolved_nttp_expr(e, rw);
                }
                let rej = self.last_eval_rejected();
                self.note_expr_eval_rejected(e, rej);
                self.note_reflection_arg_key(v, at)?;
                self.builder().template_param_object(cty, v);
                Ok(TemplateArg::value(canon, v))
            }
            Err(f) => {
                let d = self.diag(DiagId::sema_expr_not_cce, at).arg("non-type template argument");
                let d = Self::with_failure_notes(d, f);
                self.emit(d);
                Err(())
            }
        }
    }

    /// Value-dependent argument `e` (of a known type) for a non-type
    /// parameter of class type `pty`, converted to `const pty` as the
    /// parameter's object is initialized ([temp.arg.nontype]/2): the
    /// converted, still value-dependent expression (`e` itself when it
    /// has that class type already), `Err` once diagnosed (WP-1497).
    pub(crate) fn convert_dependent_class_nttp_arg(
        &mut self,
        pty: QualType,
        e: ExprId,
        at: Loc,
    ) -> Result<ExprId, ()> {
        let canon = crate::conv::strip_cv(self, self.ast.types.canonical(pty));
        let ety = self.ast.exprs.get(e).ty();
        if crate::conv::strip_cv(self, self.ast.types.canonical(ety)) == canon {
            return Ok(e);
        }
        let cty = self.ast.types.qualify(canon, Quals::CONST);
        let c = self.perform_init(cty, Initializer::Expr(e), at, false);
        if self.is_err_expr(c) || self.has_errors_in(c) { Err(()) } else { Ok(c) }
    }

    /// Clang 22 (`CheckConvertedConstantExpression` called from
    /// `CheckTemplateArgument`) follows a conversion error in a non-type
    /// template argument with "template parameter is declared here" at
    /// the parameter `ploc`; clang 19 does not.
    pub(crate) fn note_nttp_param(&self, d: Diag, ploc: Option<Loc>) -> Diag {
        match ploc {
            Some(l) if self.clang_compat >= 22 => {
                d.note(DiagId::note_template_param_here, kiln_source::Span::empty(l))
            }
            _ => d,
        }
    }

    /// clang `CheckConvertedConstantExpression`: a reference never binds
    /// to a bit-field in a converted constant expression
    /// ([dcl.init.ref]/5.4: a `const T&` would bind a temporary, a `T&`
    /// not at all). `Err` after the diagnostic at `at` when `e` names one.
    fn ref_arg_not_bitfield(&self, e: ExprId, at: Loc, ploc: Option<Loc>) -> Result<(), ()> {
        if crate::conv::source_bit_field(self, e).is_none() {
            return Ok(());
        }
        let d = self.diag(DiagId::sema_cce_ref_binds_bitfield, at);
        let d = self.note_nttp_param(d, ploc);
        self.emit(d);
        Err(())
    }

    /// [`Sema::note_template_arg_use`] for the function a reference
    /// template argument `e`, converted to `c`, names in a template.
    fn note_ref_template_arg_use(&mut self, c: ExprId, e: ExprId) {
        if self.in_template()
            && self.unevaluated == 0
            && let Some(f) = self.referenced_decl_of_callee(c)
            && self.kind_of(f).is_function()
        {
            self.note_template_arg_use(f, self.eloc(e));
        }
    }

    /// Converts argument `e` of a reference-typed non-type template
    /// parameter `pty` ([temp.arg.nontype]/2): the reference is bound as
    /// in copy-initialization and the result must be a constant
    /// expression designating an object or function with static storage;
    /// the argument value is that address (a pointer value), keyed at the
    /// canonical reference type.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn convert_ref_nttp_arg(
        &mut self,
        pty: QualType,
        e: ExprId,
        at: Loc,
        ploc: Option<Loc>,
    ) -> Result<TemplateArg, ()> {
        if !self.check_nttp_type(pty, at) {
            return Err(());
        }
        let canon = self.ast.types.canonical(pty);
        // clang `CheckConvertedConstantExpression`: the conversion must
        // exist and must not bind the reference to a temporary.
        self.ref_arg_not_bitfield(e, at, ploc)?;
        let info = self.arg_info(e);
        let ety = self.ety(e);
        let ics = self.try_implicit_conversion(&info, pty, IcsOptions::NONE);
        if ics.is_bad() {
            let d = self
                .diag(DiagId::sema_cce_not_implicitly_convertible, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, ploc);
            self.emit(d);
            return Err(());
        }
        // [expr.const]/12: binding to a base class subobject is a
        // derived-to-base conversion ([over.ics.ref]/1), which a
        // converted constant expression may not use, also after a
        // user-defined conversion (`const B&` given a `D`, WP-561).
        let scs = match &ics {
            Ics::Standard(s) => Some(s),
            Ics::UserDefined(u) => Some(&u.after),
            _ => None,
        };
        if scs.is_some_and(|s| !self.cce_second_allowed(s)) {
            let d = self
                .diag(DiagId::sema_cce_conversion_not_allowed, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, ploc);
            self.emit(d);
            return Err(());
        }
        let c = self.perform_init(pty, Initializer::Expr(e), at, false);
        if self.is_err_expr(c) || self.has_errors_in(c) {
            return Err(());
        }
        self.note_ref_template_arg_use(c, e);
        let mut inner = c;
        for _ in 0..MAX_DEPTH {
            match self.ast.exprs.get(inner).kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => {
                    inner = self.ast.exprs.operand(inner);
                }
                _ => break,
            }
        }
        if self.ast.exprs.get(inner).kind() == ExprKind::MaterializeTemporaryExpr {
            let d = self
                .diag(DiagId::sema_cce_ref_binds_temporary, at)
                .arg(self.ty_arg(ety))
                .arg(self.ty_arg(pty));
            let d = self.note_nttp_param(d, ploc);
            self.emit(d);
            return Err(());
        }
        // The value is the referent's address: evaluate the built-in `&`
        // of the bound glvalue (never an overloaded `operator&`).
        let rt = self.ety(c);
        let pt = self.ast.types.pointer_to(rt);
        let loc = self.ast.exprs.get(c).loc();
        let a = self.builder().unary(UnaryOp::AddrOf, c, pt, loc, ExprFlags::NONE);
        // A referent that is a templated static makes this `&`
        // value-dependent ([temp.dep.constexpr]/5). Such an argument is
        // made dependent when the template-id is formed
        // (`by_address_template_args`); one reaching here (a parameter
        // whose type only substitution makes a reference) is bound to the
        // definition's entity.
        if !self.expr_is_value_dependent(c) && self.expr_is_value_dependent(a) {
            self.ast.exprs.clear_value_dependent(a);
        }
        let a = self.act_on_constant_full_expr(a);
        let r = self.eval_const(a, EvalContext::converted(at));
        if r.is_ok() {
            let rej = self.last_eval_rejected();
            self.note_expr_eval_rejected(e, rej);
        }
        // The Oven reports the address of an automatic variable or a consteval
        // declaration as a pointer: here it is the reference's referent.
        let r = r.map_err(|mut f| {
            if let Some(n) = f.notes.first_mut()
                && (n.msg.starts_with("pointer to '")
                    || n.msg.starts_with("pointer to a consteval declaration"))
            {
                n.msg.replace_range(.."pointer".len(), "reference");
            }
            f
        });
        let r = r.and_then(|v| {
            // [temp.arg.nontype]/3: the referent has static storage
            // duration (an automatic variable's address is not constant).
            match self.ast.consts.scalar(v) {
                Some(Scalar::Pointer { base: PtrBase::Decl(d), .. }) if self.is_automatic(d) => {
                    let n = format!(
                        "reference to '{}' is not a constant expression",
                        self.decl_name(d)
                    );
                    let notes = vec![
                        Note { loc: at, msg: n },
                        Note { loc: self.ast.decls.get(d).loc(), msg: "declared here".into() },
                    ];
                    Err(EvalFailure { kind: FailKind::NotConstant, notes })
                }
                // Re-keyed at the reference type: printed without `&`
                // (`T<gi>`), as clang.
                Some(Scalar::Pointer { base, offset, designated, past, unions, .. }) => Ok(self
                    .ast
                    .consts
                    .push_scalar(Scalar::Pointer {
                        ty: canon,
                        base,
                        offset,
                        designated,
                        past,
                        unions,
                    })
                    .unwrap_or(v)),
                _ => Ok(v),
            }
        });
        match r {
            Ok(v) if self.invalid_template_arg_base(v, true, at) => Err(()),
            Ok(v) if self.pre_cxx20_address_arg(v, e, pty, ploc) => Err(()),
            Ok(v) => {
                if ety == QualType::OVERLOAD || (inner != e && self.overload_set_of(e).is_some()) {
                    self.note_resolved_nttp_expr(e, inner);
                }
                Ok(TemplateArg::value(canon, v))
            }
            Err(f) => {
                let d = self.diag(DiagId::sema_expr_not_cce, at).arg("non-type template argument");
                let d = Self::with_failure_notes(d, f);
                self.emit(d);
                Err(())
            }
        }
    }

    /// A `void *` argument pointing to the first element of an array
    /// variable is the same argument as one pointing to the array (clang's
    /// `CheckTemplateArgument` ignores the array-to-pointer decay and
    /// keys both by the declaration): its designated type is the
    /// variable's ([temp.type]/2.4, [temp.arg.nontype]).
    pub(crate) fn undecayed_void_ptr_arg(&mut self, v: ConstValueId) -> ConstValueId {
        let Some(Scalar::Pointer {
            ty,
            base: PtrBase::Decl(d),
            offset: 0,
            designated: Some(t),
            past: false,
            unions,
        }) = self.ast.consts.scalar(v)
        else {
            return v;
        };
        let types = &self.ast.types;
        let Some(whole) = self.ast.decls.get(d).ty().map(|q| types.canonical(q)) else {
            return v;
        };
        let unq = |q: QualType| types.canonical(q).without_quals();
        match types.element(whole) {
            Some(e) if types.is_array(whole) && (unq(e) == unq(t) || unq(whole) == unq(t)) => {
                let s = Scalar::Pointer {
                    ty,
                    base: PtrBase::Decl(d),
                    offset: 0,
                    designated: Some(whole),
                    past: false,
                    unions,
                };
                self.ast.consts.push_scalar(s).unwrap_or(v)
            }
            _ => v,
        }
    }

    /// Whether `d` is a variable or parameter with automatic storage
    /// duration.
    fn is_automatic(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        match n.kind() {
            DeclKind::ParmVar => true,
            DeclKind::Var => {
                self.ast.decls.var(d).is_some_and(|v| {
                    matches!(v.spec.storage(), VarStorage::None | VarStorage::Register)
                }) && n.ctx().is_some_and(|c| self.ast.decls.get(c).kind().is_function())
            }
            _ => false,
        }
    }

    /// The expression a non-type template argument value stands for
    /// when substituted (clang's
    /// `BuildExpressionFromNonTypeTemplateArgument`): a literal of an
    /// integral or enumeration value, else [`Self::nttp_value_expr`].
    /// `None` for values not yet supported.
    pub(crate) fn nttp_arg_expr(
        &mut self,
        ty: QualType,
        value: ConstValueId,
        loc: Loc,
    ) -> Option<ExprId> {
        // A wide `_BitInt` (any value), or an integer outside `i128` (an
        // `unsigned __int128` above `i128::MAX`): a literal of the
        // argument's exact bits.
        let wide = matches!(
            self.ast.types.canonical_view(ty),
            TypeView::BitInt { width, .. } if width > 128
        );
        let int = matches!(self.ast.consts.scalar(value), Some(Scalar::Int { .. }));
        if int && self.ast.types.as_enum(ty).is_none() && (wide || self.const_int(value).is_none())
        {
            return Some(self.ast.builder().wide_int_literal(ty, value, Radix::Decimal, loc));
        }
        let Some(v) = self.const_int(value) else {
            // Class, pointer and null values (§6.10).
            return self.nttp_value_expr(ty, value, loc);
        };
        let t = &self.ast.types;
        if let Some(en) = t.as_enum(ty) {
            let it =
                self.ast.decls.enumeration(en).and_then(|d| d.int_type).unwrap_or(QualType::INT);
            let lit = self.nttp_int_literal(it, v, loc);
            return Some(self.ast.builder().cast(
                ExprKind::CStyleCastExpr,
                CastKind::IntegralCast,
                lit,
                ty,
                ValueCategory::PRValue,
                None,
                loc,
                ExprFlags::NONE,
            ));
        }
        let kind = match t.builtin(ty) {
            Some(BuiltinType::Bool) => {
                return Some(self.ast.builder().bool_literal(ty, v != 0, loc));
            }
            Some(BuiltinType::Char | BuiltinType::SChar | BuiltinType::UChar) => {
                Some(CharKind::Ascii)
            }
            Some(BuiltinType::WChar) => Some(CharKind::Wide),
            Some(BuiltinType::Char8) => Some(CharKind::Utf8),
            Some(BuiltinType::Char16) => Some(CharKind::Utf16),
            Some(BuiltinType::Char32) => Some(CharKind::Utf32),
            Some(_) => None,
            None if matches!(t.canonical_view(ty), TypeView::BitInt { .. }) => None,
            None => return None,
        };
        if let Some(kind) = kind {
            let u = u32::try_from(v & 0xffff_ffff).unwrap_or(0);
            return Some(self.ast.builder().char_literal(ty, kind, u, loc));
        }
        Some(self.nttp_int_literal(ty, v, loc))
    }

    /// The integer literal of `v` at type `ty`.
    pub(crate) fn nttp_int_literal(&mut self, ty: QualType, v: i128, loc: Loc) -> ExprId {
        if let Ok(u) = u64::try_from(v) {
            self.ast.builder().int_literal(ty, u, Radix::Decimal, loc)
        } else {
            let c = self.int_const(ty, v);
            self.ast.builder().wide_int_literal(ty, c, Radix::Decimal, loc)
        }
    }

    /// The expression a non-type template argument value of class,
    /// pointer or null type stands for when substituted (clang's
    /// `BuildExpressionFromNonTypeTemplateArgument`): an lvalue naming
    /// the template parameter object, `&x` / `&f` / `f`, or a null
    /// pointer converted to `ty`. `None` for values handled elsewhere
    /// (integers) or not yet supported.
    #[allow(clippy::too_many_lines, reason = "one arm per `Scalar` kind of the value")]
    pub(crate) fn nttp_value_expr(
        &mut self,
        ty: QualType,
        v: ConstValueId,
        loc: Loc,
    ) -> Option<ExprId> {
        if self.ast.types.as_record(ty).is_some() {
            // The template parameter object holding `v` ([temp.param]/8),
            // made here for a value that did not come from a template
            // argument (a spliced value reflection, WP-550).
            let key = self.ast.types.reflection_arg_key(v);
            let d = if let Some(d) = self.ast.templates.param_object(key) {
                d
            } else {
                let canon = self.ast.types.canonical(ty);
                let canon = crate::conv::strip_cv(self, canon);
                let cty = self.ast.types.qualify(canon, Quals::CONST);
                self.builder().template_param_object(cty, v)
            };
            let q = self.ast.decls.get(d).ty()?;
            self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
            return Some(self.builder().decl_ref(
                d,
                q,
                loc,
                None,
                NonOdrUse::None,
                ExprFlags::NONE,
            ));
        }
        if self.ast.types.as_complex(ty).is_some()
            || matches!(self.ast.types.canonical_view(ty), TypeView::Vector { .. })
        {
            // A `_Complex` or GNU/clang vector argument (scalar extensions
            // clang admits as structural types from C++20; clang
            // `BuildExpressionFromNonTypeTemplateArgument`'s
            // `StructuralValue`): the constant itself, as no literal of the
            // language spells it (WP-810, WP-3896).
            let o = self.builder().opaque_value_of(ty, ValueCategory::PRValue, loc);
            return Some(self.builder().constant_expr(o, Some(v)));
        }
        match self.ast.consts.scalar(v)? {
            // A `std::meta::info` argument (-freflection spike): the
            // reflect-expression designating the same entity.
            Scalar::Reflection { id, alignment, .. } => {
                let r = self.ast.reflections.get(id);
                let expr = self.builder().reflect_expr(r, ty, loc, loc);
                Some(if alignment == 0 {
                    expr
                } else {
                    self.builder().constant_expr(expr, Some(v))
                })
            }
            // A floating-point argument ([temp.arg.nontype]/1): the
            // literal of its value (clang `FloatingLiteral::Create`).
            Scalar::Float { .. } => Some(self.builder().float_literal(ty, v, loc)),
            Scalar::Null { .. } => {
                let n = self.builder().nullptr_literal(QualType::NULLPTR, loc);
                if self.is_nullptr_type(ty) {
                    return Some(n);
                }
                crate::conv::implicit_convert(self, n, ty, crate::conv::ConvCtx::Initialization)
                    .ok()
            }
            // A pointer into an object with static storage and no
            // declaration (a `define_static_array` element, P3491 §3.5.1):
            // the constant itself, which no expression of the program
            // spells.
            // A reference argument bound to such an object (a
            // `reflect_constant_array` result substituted for `const T
            // (&)[N]`): the lvalue `*p` of that constant pointer.
            Scalar::Pointer { base: base @ PtrBase::Const(_), offset, unions, .. }
                if self.ast.types.is_reference(ty) =>
            {
                let target = self.ast.types.pointee(ty)?;
                self.const_object_lvalue(base, offset, target, unions, loc)
            }
            Scalar::Pointer { base: PtrBase::Const(_), .. } => {
                let o = self.builder().opaque_value_of(ty, ValueCategory::PRValue, loc);
                Some(self.builder().constant_expr(o, Some(v)))
            }
            Scalar::Pointer { ty: pty, base, offset, unions, .. }
                if self.is_subobject_ptr(ty, pty, base, offset) =>
            {
                self.subobject_arg_expr(ty, pty, base, (offset, unions), loc).or_else(|| {
                    // A pointer past the end of an object or array (`arr
                    // + 4`, `&x + 1`; [temp.arg.nontype]/3 does not
                    // exclude it, [basic.compound]/3): no subobject lies
                    // there, and no expression of the program names it
                    // without arithmetic, so the constant itself stands
                    // for it, as clang's structural-value argument
                    // (`BuildExpressionFromNonTypeTemplateArgument`).
                    (!self.ast.types.is_reference(ty)).then(|| {
                        let o = self.builder().opaque_value_of(ty, ValueCategory::PRValue, loc);
                        self.builder().constant_expr(o, Some(v))
                    })
                })
            }
            Scalar::Pointer { base, offset: 0, .. } => {
                // The object of a CWG 3135 holding variable (a tuple-like
                // binding whose `get` returns a prvalue) is named by its
                // binding (WP-1829).
                let held = match base {
                    PtrBase::Temporary(t) => Some(self.ast.holding_object_binding(t)?),
                    _ => None,
                };
                let (PtrBase::Decl(d) | PtrBase::Function(d)) = held.map_or(base, PtrBase::Decl)
                else {
                    return None;
                };
                let r = if self.kind_of(d) == DeclKind::TemplateParamObject {
                    let q = self.ast.decls.get(d).ty()?;
                    self.builder().decl_ref(d, q, loc, None, NonOdrUse::None, ExprFlags::NONE)
                } else {
                    self.build_decl_ref(d, loc)
                };
                let t = &self.ast.types;
                if t.is_reference(ty) {
                    if let Some(pt) = t.pointee(ty)
                        && !t.same_type(self.ety(r), pt)
                    {
                        let vc = self.ast.exprs.get(r).value_category();
                        return Some(self.builder().cast(
                            ExprKind::ImplicitCastExpr,
                            CastKind::NoOp,
                            r,
                            pt,
                            vc,
                            None,
                            loc,
                            ExprFlags::NONE,
                        ));
                    }
                    return Some(r);
                }
                let rt = self.ety(r);
                // A pointer to the whole array itself (`int (*)[2]`,
                // `const int (*)[2]`, `const int (*)[]`, the argument `&arr`)
                // takes its address below; a pointer to an array element
                // (`int *` for `arr`, `const int (*)[3]` for `int m[2][3]`)
                // decays ([conv.array]; WP-3914).
                let to_whole_array =
                    self.ast.types.pointee(ty).is_some_and(|p| self.ast.types.similar(rt, p));
                if self.ast.types.is_array(rt) && !to_whole_array {
                    // `arr` as a pointer argument: the array decays ([conv.array]).
                    return crate::conv::implicit_convert(
                        self,
                        r,
                        ty,
                        crate::conv::ConvCtx::Initialization,
                    )
                    .ok();
                }
                let a = self.act_on_unary(UnaryOp::AddrOf, r, loc);
                let at = self.ety(a);
                if self.ast.types.canonical(at) == self.ast.types.canonical(ty) {
                    Some(a)
                } else if let Ok(c) =
                    crate::conv::implicit_convert(self, a, ty, crate::conv::ConvCtx::Initialization)
                {
                    Some(c)
                } else if self.ast.types.pointee(at).is_some_and(|p| self.ast.types.is_function(p))
                    && self.ast.types.pointee(ty).is_some_and(|p| self.ast.types.is_void(p))
                {
                    // Compat-19 function-pointer-to-`void *` NTTP argument:
                    // clang 19's `BuildExpressionFromDeclTemplateArgument`
                    // wraps `&fn` in an `ImplicitCastExpr <BitCast>`.
                    Some(self.builder().cast(
                        ExprKind::ImplicitCastExpr,
                        CastKind::BitCast,
                        a,
                        ty,
                        ValueCategory::PRValue,
                        None,
                        loc,
                        ExprFlags::NONE,
                    ))
                } else {
                    None
                }
            }
            // A non-null pointer to member: `&C::m` of the member's own
            // class, converted to the parameter's type along the value's
            // base/derived path, by a `static_cast` towards a base (clang
            // `BuildExpressionFromDeclTemplateArgument`).
            Scalar::MemberPtr { member, derived, .. } => {
                let class = self.declaring_class(member)?;
                let declared = self.ast.decls.get(member).ty()?;
                let class_ty = self.tag_type(class).ty();
                // Qualified by the class (`&S<long>::m`), as clang's is.
                let qualifier = Some(self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: None,
                    ty: class_ty.into(),
                    template_kw: false,
                }));
                let extra = kiln_ast::expr::DeclRefExtra {
                    qualifier,
                    template_args: None,
                    found_decl: None,
                };
                let r = self.builder().decl_ref(
                    member,
                    declared,
                    loc,
                    Some(extra),
                    NonOdrUse::None,
                    ExprFlags::NONE,
                );
                // The member function is odr-used as the expression names
                // it ([basic.def.odr]/4; clang builds it with
                // `BuildDeclarationNameExpr`, which marks it referenced),
                // so a member of a class template specialization is
                // instantiated ([temp.inst]/5). Its argument may come from
                // a default template argument formed in a template head,
                // where nothing is odr-used (`template<auto C =
                // &X<T>::f>`, WP-1724). A pure virtual function is not
                // named by an expression that forms a pointer to member
                // ([basic.def.odr]/4): only referenced.
                if self.is_pure_virtual(member) {
                    self.ast.decls.set_flags(member, DeclFlags::REFERENCED);
                } else if self.kind_of(member).is_function() {
                    self.mark_function_referenced(member, loc);
                }
                let mp = self.ast.types.member_pointer(declared, class_ty);
                let a =
                    self.builder().unary(UnaryOp::AddrOf, r, mp, loc, ExprFlags::CANNOT_OVERFLOW);
                if self.ast.types.canonical(mp) == self.ast.types.canonical(ty) {
                    Some(a)
                } else if derived {
                    let c = self.act_on_cast(crate::expr::CastStyle::Static, ty, a, loc, loc);
                    (!self.is_err_expr(c)).then_some(c)
                } else {
                    crate::conv::implicit_convert(self, a, ty, crate::conv::ConvCtx::Initialization)
                        .ok()
                }
            }
            _ => None,
        }
    }

    /// A braced-init-list template argument (P2308R1, [temp.arg.general]
    /// /1): kept as written, nested lists and designators included, until
    /// [`Sema::braced_template_arg`] gives it back to initialize the
    /// parameter.
    pub fn act_on_braced_template_arg(&mut self, l: &crate::init::InitList) -> ExprId {
        if self.list_has_expr_error(l) {
            let e = self.recover_err(&Self::list_exprs(l), l.lbrace);
            return self.mark_expr_error(e);
        }
        self.dependent_init_list_raw(l)
    }

    /// The braced-init-list behind template argument `e`, if it is one
    /// (a `void` `InitListExpr`, as written or substituted).
    pub(crate) fn braced_template_arg(&self, e: ExprId) -> Option<crate::init::InitList> {
        use crate::init::{Designator, InitItem, InitValue};
        use kiln_ast::expr::Designator as AstDesignator;
        let ex = &self.ast.exprs;
        let n = ex.get(e);
        if n.kind() != ExprKind::InitListExpr || n.ty() != QualType::VOID {
            return None;
        }
        let kids: Vec<ExprId> = self.ast.lists.iter::<ExprId>(ex.init_list_inits(e)).collect();
        let items = kids
            .into_iter()
            .map(|x| {
                let (designator, x) = if ex.get(x).kind() == ExprKind::DesignatedInitExpr {
                    let ds = ex.designators(x).iter().map(|d| match *d {
                        AstDesignator::Field { name, loc } => Designator::Field(name, loc, loc),
                        AstDesignator::Index { index, loc } => Designator::Index(index, loc),
                        AstDesignator::Range { first, last, loc, ellipsis } => {
                            Designator::Range(first, last, loc, ellipsis)
                        }
                    });
                    (ds.collect(), ex.designated_init(x))
                } else {
                    (Vec::new(), x)
                };
                let value = self.braced_template_arg(x).map_or(InitValue::Expr(x), InitValue::List);
                InitItem { designator, value }
            })
            .collect();
        Some(crate::init::InitList {
            items,
            lbrace: n.loc(),
            rbrace: ex.end_loc(e).unwrap_or(n.loc()),
        })
    }
}
