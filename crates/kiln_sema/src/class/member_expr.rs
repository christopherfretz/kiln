//! Class members in expressions (spec/sema-class.md §2.5/§2.6; WP-066b):
//! implicit `this->` ([expr.prim.id.general]/3), `e.m` / `e->m`
//! ([expr.ref]), calls of non-static member functions ([expr.call]/2,
//! [over.match.funcs]/4-5 for a single candidate), `&C::m`
//! ([expr.unary.op]/3) and `.*` / `->*` ([expr.mptr.oper]).

use kiln_ast::decl::{DeclFlags, DeclKind, FnStorage};
use kiln_ast::expr::{
    BinaryOp, CastKind, DeclRefExtra, ExprFlags, ExprKind, NonOdrUse, UnaryOp, ValueCategory,
};
use kiln_ast::types::{Quals, RefQual, TagKeyword, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::conv::bases::{
    BaseSearch, ambiguous_paths_string, find_base, is_derived_from, path_list, same_class,
};
use crate::conv::{self};
use crate::expr::CallCallee;
use crate::init::InitList;
use crate::lookup::{DtorLookupOrigin, DtorTypeLookup, LookupKind};
use crate::type_diff::DiffArgs as _;

/// The object of a destructor member access (`x.~T`, `p->~T`).
#[derive(Clone, Copy, Debug)]
struct DtorObject {
    /// The object expression as written (after any `operator->` chain).
    base: ExprId,
    /// The converted object (the pointer for `->`).
    b: ExprId,
    /// The object type (the pointee for `->`; dependent if unknown).
    ty: QualType,
    /// The complete class of a class object.
    def: Option<DeclId>,
    /// `->` (cleared when `operator->` is not used).
    arrow: bool,
}

/// The destructor name `~Q` of a pseudo-destructor name with a first
/// type-name (`p->S::F::~Q`): an identifier still to look up, or the type
/// a simple-template-id `Q<args>` formed (WP-1155).
#[derive(Clone, Copy)]
enum PseudoDtorName {
    Ident(kiln_source::symbol::Symbol),
    Type(QualType, kiln_source::symbol::Symbol),
}

/// How a destructor name in a member access was qualified.
#[derive(Clone, Copy, Debug)]
enum DtorQual {
    /// `x.~T`.
    None,
    /// `x.N::~T` on a class object: the qualifier as written.
    Written(crate::using::Qualifier),
    /// `p->T::~T` on a scalar or dependent object, or such a name
    /// substituted: a class type is named through itself.
    Implied,
}

type QualifiedDtorType = (QualType, DeclId, Option<DeclId>, DtorLookupOrigin);

/// A name of a non-static member whose meaning depends on the operand it
/// appears in (spec/sema-class.md §2.6): `&C::m` forms a pointer to
/// member; anything else needs an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct MemberRef {
    /// The member.
    pub(crate) decl: DeclId,
    /// No object: an error unless `&` consumes the name
    /// ([expr.prim.id.general]/4).
    pub(crate) error: bool,
    /// Named by a qualified-id (only `&C::m` forms a pointer to member).
    pub(crate) qualified: bool,
    /// Where the qualified-id begins, when `e` is a `MemberExpr` (the
    /// `DeclRefExpr` of `&C::m` begins at its qualifier).
    pub(crate) begin: Option<Loc>,
}

const CV: Quals = Quals::CV;

impl Sema<'_, '_> {
    /// Whether member function `m` is pure virtual (on any redeclaration):
    /// an expression names it only as an explicitly qualified id-expression
    /// that does not form a pointer to member ([basic.def.odr]/4).
    pub(crate) fn is_pure_virtual(&self, m: DeclId) -> bool {
        self.ast.redecls_of(m).any(|r| self.ast.decls.function(r).is_some_and(|f| f.spec.is_pure()))
    }

    /// Whether the name `x` (a `DeclRefExpr` or `MemberExpr` of kind
    /// `kind`) refers to a pure virtual function without naming it
    /// ([basic.def.odr]/4): a `DeclRefExpr` of a member function is the
    /// operand of `&C::f` (a pointer to member), and a member access
    /// without a qualifier dispatches virtually. Neither odr-uses it.
    pub(crate) fn names_pure_virtual_unused(&self, x: ExprId, kind: ExprKind) -> bool {
        let d = self.ast.exprs.decl(x);
        matches!(self.kind_of(d), DeclKind::CXXMethod | DeclKind::CXXConversion)
            && !self.is_static_method(d)
            && self.is_pure_virtual(d)
            && (kind == ExprKind::DeclRefExpr
                || kind == ExprKind::MemberExpr
                    && self.ast.exprs.decl_ref_extra(x).is_none_or(|e| e.qualifier.is_none()))
    }

    /// A static member function.
    pub(crate) fn is_static_method(&self, d: DeclId) -> bool {
        self.kind_of(d) == DeclKind::CXXMethod
            && self.ast.decls.function(d).is_some_and(|f| f.spec.storage() == FnStorage::Static)
    }

    /// A non-static data member (of a class, not of an anonymous union at
    /// namespace or block scope) or non-static member function.
    pub(crate) fn is_class_member_ref(&self, d: DeclId) -> bool {
        match self.kind_of(d) {
            DeclKind::Field | DeclKind::CXXConversion | DeclKind::CXXDestructor => true,
            DeclKind::IndirectField => self
                .ast
                .lists
                .iter::<DeclId>(self.ast.indirect_field_chain(d))
                .next()
                .is_some_and(|h| self.kind_of(h) == DeclKind::Field),
            DeclKind::CXXMethod => !self.is_static_method(d),
            _ => false,
        }
    }

    /// The type of `this` and the class it points to, where `this` may
    /// be used.
    pub(crate) fn this_class(&self) -> Option<(QualType, DeclId)> {
        let t = self.current_this()?;
        let p = self.pointee_sugared(t)?;
        let r = self.ast.types.as_record(p)?;
        Some((t, self.ast.definition(r).unwrap_or(r)))
    }

    /// The class of `*this` if it is (derived from) the class declaring
    /// member `d`: the object of an implicit member access.
    pub(crate) fn implicit_object_class(&self, d: DeclId) -> Option<DeclId> {
        let declaring = self.declaring_class(d)?;
        let (_, c) = self.this_class()?;
        self.derived_inclusive(c, declaring).then_some(c)
    }

    /// [expr.prim.id.general]/3: `Q::m` names a member of `*this` only
    /// when `Q` is the class of `*this` or one of its bases; a qualifier
    /// naming an unrelated class (a sibling deriving from the same base)
    /// leaves the member without an object (clang
    /// `CheckQualifiedMemberReference`). False for anything dependent.
    fn qualifier_not_this_class(&self, class: DeclId, nns: Option<kiln_ast::NnsId>) -> bool {
        let Some(nns) = nns else { return false };
        let kiln_ast::types::Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else {
            return false;
        };
        if self.ast.types.is_dependent(ty) || self.has_dependent_bases(class) {
            return false;
        }
        let Some(q) = self.ast.types.as_record(ty) else { return false };
        let q = self.ast.definition(q).unwrap_or(q);
        let class = self.ast.definition(class).unwrap_or(class);
        !same_class(self, q, class) && !is_derived_from(self, class, q)
    }

    /// Whether an id-expression naming instance member `d` (or a member
    /// template of instance member functions) is an implicit
    /// `this->Q::name` resolved at instantiation: `d`'s class is not
    /// (yet) known to be a base of `*this`, whose class has a dependent
    /// base ([temp.dep.type]/6; clang `IMA_Dependent`).
    pub(crate) fn member_via_dependent_base(&self, d: DeclId) -> bool {
        let d = if self.kind_of(d) == DeclKind::FunctionTemplate {
            self.pattern_of(d).unwrap_or(d)
        } else {
            d
        };
        self.is_class_member_ref(d)
            && self.implicit_object_class(d).is_none()
            && self.this_class().is_some_and(|(_, c)| self.has_dependent_bases(c))
    }

    /// The type of a dependent `this` that may still turn out to point to
    /// a class derived from the class declaring member `d`
    /// ([class.mfct.non.static]/2, [temp.dep.type]/2): the class of
    /// `*this` is not (derived from) `d`'s class, but a base on the way is
    /// dependent, so the relation is decided at instantiation (clang's
    /// `IsProvablyNotDerivedFrom` is false and the access is
    /// `IMA_Instance`). libc++ `basic_ostream<C, T>` calls
    /// `ios_base::flags()` through its dependent base `basic_ios<C, T>`.
    pub(crate) fn dependent_implicit_this(&self, d: DeclId) -> Option<QualType> {
        self.declaring_class(d)?;
        let (this_ty, c) = self.this_class()?;
        let obj_ty = self.ast.types.pointee(this_ty)?;
        if !self.ast.types.is_dependent(obj_ty) {
            return None;
        }
        let mut seen = Vec::new();
        let mut stack = vec![c];
        while let Some(r) = stack.pop() {
            let Some(def) = self.ast.definition(r) else { continue };
            if seen.contains(&def) {
                continue;
            }
            seen.push(def);
            for b in self.ast.decls.bases(def, &self.ast.lists) {
                if self.is_dependent_type(b.ty) {
                    return Some(this_ty);
                }
                if let Some(br) = self.ast.types.as_record(b.ty) {
                    stack.push(br);
                }
            }
        }
        None
    }

    /// `this->N::m` for a member `m` of a class that `*this` may derive
    /// from only through a dependent base ([`Self::dependent_implicit_this`]):
    /// a `CXXDependentScopeMemberExpr` on `this`, resolved at
    /// instantiation like the explicit `this->N::m`.
    pub(crate) fn dependent_implicit_member(
        &mut self,
        this_ty: QualType,
        name: kiln_ast::names::DeclName,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        self.note_this_use(loc);
        self.dependent_implicit_access(this_ty, name, nns, loc)
    }

    /// [`Self::dependent_implicit_member`] for the overload set `decls`:
    /// `this` is captured now only when every candidate is an instance
    /// member, else once one wins at instantiation.
    pub(crate) fn dependent_implicit_set(
        &mut self,
        this_ty: QualType,
        decls: &[DeclId],
        name: kiln_ast::names::DeclName,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        if decls.iter().all(|&d| self.is_instance_member(self.templated_or_self(d))) {
            self.dependent_implicit_member(this_ty, name, nns, loc)
        } else {
            self.dependent_implicit_access(this_ty, name, nns, loc)
        }
    }

    /// [`Self::dependent_implicit_member`] without capturing `this`: for
    /// an overload set with a static member, whose call uses `this` only
    /// if an instance member wins at instantiation.
    pub(crate) fn dependent_implicit_access(
        &mut self,
        this_ty: QualType,
        name: kiln_ast::names::DeclName,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        let this = self.build_this(this_ty, true, loc);
        let b = conv::decay_dependent(self, this);
        self.builder().dependent_member(Some(b), true, name, false, nns, None, loc)
    }

    /// An id-expression naming the non-static member `d`
    /// ([expr.prim.id.general]/3): `(*this).d` where `this` may be used
    /// and its class is (derived from) `d`'s class; otherwise a
    /// `DeclRefExpr` that only `&C::m` ([expr.unary.op]/3) or an
    /// unevaluated operand may use (spec/sema-class.md §2.6).
    pub(crate) fn implicit_member_ref(
        &mut self,
        d: DeclId,
        loc: Loc,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
    ) -> ExprId {
        self.implicit_member_ref_targs(d, loc, shadow, nns, None)
    }

    /// [`Self::implicit_member_ref`] keeping explicit template arguments
    /// `targs` written on a resolved member function template-id (`&C::mt<A>`).
    pub(crate) fn implicit_member_ref_targs(
        &mut self,
        d: DeclId,
        loc: Loc,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
        targs: Option<kiln_ast::ids::ArgListId>,
    ) -> ExprId {
        // As `member_ref_without_object`: an invalid field (`Ts m;`,
        // [temp.variadic]/12) names nothing, silently.
        if self.ast.decls.get(d).has(DeclFlags::INVALID)
            && !self.ast.decls.get(d).kind().is_function()
        {
            return self.recover_err(&[], loc);
        }
        let qualified = nns.is_some();
        // `&C::m` names the member without an object ([expr.unary.op]/3):
        // never rewrite it to `this->C::m` (clang's
        // `BuildPossibleImplicitMemberExpr` with `isAddressOfOperand`),
        // which would capture `this` in a lambda or trigger a static member
        // function declaration's `this` watch ([expr.prim.this]/3).
        let addr_operand = std::mem::take(&mut self.address_operand);
        if addr_operand && qualified {
            return self.member_ref_without_object_targs(d, loc, shadow, nns, targs);
        }
        if let Some(class) = self.implicit_object_class(d)
            && let Some((this_ty, _)) = self.this_class()
            && !self.qualifier_not_this_class(class, nns)
        {
            self.note_this_use(loc);
            self.check_contract_implicit_this(loc);
            let this = self.build_this(this_ty, true, loc);
            let obj_ty = self.ast.types.pointee(this_ty).unwrap_or(QualType::ERROR);
            self.diagnose_deprecated(d, loc);
            self.check_sve_use(d, loc);
            let _ = self.check_long_double_use(d, loc);
            let e = self.member_of_object(this, obj_ty, class, true, d, shadow, nns, loc);
            if qualified && !self.is_err_expr(e) {
                self.member_refs
                    .insert(e, MemberRef { decl: d, error: false, qualified, begin: None });
            }
            return e;
        }
        if let Some(this_ty) = self.dependent_implicit_this(d) {
            let name = self.ast.decls.get(d).name();
            let e = self.dependent_implicit_member(this_ty, name, nns, loc);
            if qualified {
                // `&N::m` still forms a pointer to member
                // (`act_on_unary`).
                self.member_refs
                    .insert(e, MemberRef { decl: d, error: false, qualified, begin: None });
            }
            return e;
        }
        self.member_ref_without_object_targs(d, loc, shadow, nns, targs)
    }

    /// `N::m` built as the implicit `this->N::m` through a dependent base
    /// (`e`, [`Sema::dependent_implicit_member`]) names the single member
    /// `d`: recorded so that `&N::m` is the qualified name itself
    /// ([expr.unary.op]/3; clang forms no implicit member access for an
    /// address-of operand, so `&Int::f` of an unrelated class `Int`
    /// inside a template with a dependent base is a pointer to member).
    pub(crate) fn note_qualified_dependent_member(
        &mut self,
        e: ExprId,
        d: DeclId,
        nns: Option<kiln_ast::NnsId>,
    ) {
        if nns.is_some() && self.ast.exprs.get(e).kind() == ExprKind::CXXDependentScopeMemberExpr {
            let r = MemberRef { decl: d, error: false, qualified: true, begin: None };
            self.member_refs.insert(e, r);
        }
    }

    /// `&N::m` where [`Self::implicit_member_ref`] built `this->N::m` for
    /// a dependent `this` ([`Self::dependent_implicit_member`]): the
    /// operand is the qualified name itself ([expr.unary.op]/3), as clang
    /// does not form an implicit member access for an address-of operand.
    pub(crate) fn undo_dependent_implicit_member(&mut self, e: ExprId) -> ExprId {
        let Some(r) = self.member_refs.get(&e).copied() else { return e };
        if !r.qualified {
            return e;
        }
        let (nns, shadow) = match self.ast.exprs.get(e).kind() {
            ExprKind::CXXDependentScopeMemberExpr => {
                (self.ast.templates.expr_nns.get(e).copied(), None)
            }
            // `this->C::m` of the current instantiation whose expression is
            // type-dependent (either dependent member type, bound member on
            // dependent `this`, or an inherited member accessed through a class
            // with a dependent base, WP-4785): `&C::m` is always the qualified
            // name itself ([expr.unary.op]/3), not an implicit member access
            // (WP-669).
            ExprKind::MemberExpr if self.expr_is_type_dependent(e) => {
                let x = self.ast.exprs.decl_ref_extra(e);
                (x.and_then(|x| x.qualifier), x.and_then(|x| x.found_decl))
            }
            _ => return e,
        };
        self.member_refs.remove(&e);
        let x = self.member_ref_without_object(r.decl, self.eloc(e), shadow, nns);
        if let Some(&b) = self.ast.templates.expr_begin.get(e) {
            let _ = self.ast.templates.expr_begin.insert(x, b);
        }
        self.retarget_written_ref(e, x);
        if let Some(b) = r.begin
            && let Some(m) = self.member_refs.get_mut(&x)
        {
            m.begin = Some(b);
        }
        x
    }

    /// The `DeclRefExpr` of a non-static member named without an object:
    /// only `&C::m` ([expr.unary.op]/3) or an unevaluated operand may use
    /// it.
    pub(crate) fn member_ref_without_object(
        &mut self,
        d: DeclId,
        loc: Loc,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
    ) -> ExprId {
        self.member_ref_without_object_targs(d, loc, shadow, nns, None)
    }

    fn member_ref_without_object_targs(
        &mut self,
        d: DeclId,
        loc: Loc,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
        targs: Option<kiln_ast::ids::ArgListId>,
    ) -> ExprId {
        // clang `BuildDeclarationNameExpr`: an invalid declaration (a
        // field whose type failed) names nothing, silently.
        if self.ast.decls.get(d).has(DeclFlags::INVALID)
            && !self.ast.decls.get(d).kind().is_function()
        {
            return self.recover_err(&[], loc);
        }
        let qualified = nns.is_some();
        // The exception specification is part of the type ([dcl.fct]/14):
        // resolved before the reference takes it (clang's
        // `DiagnoseUseOfDecl`; `&A::operator==` of a defaulted `==`).
        if self.kind_of(d) == DeclKind::CXXMethod {
            self.resolve_exc_for_type(d, loc);
            // So is a placeholder return type: `&C::f<int>` instantiates
            // the definition of a member function template specialization
            // to deduce it ([dcl.spec.auto.general]/12, clang
            // `DeduceReturnType`).
            if self.check_undeduced_use(d, loc) {
                return self.recover_err(&[], loc);
            }
        }
        self.diagnose_deprecated(d, loc);
        self.check_sve_use(d, loc);
        let _ = self.check_long_double_use(d, loc);
        let declared = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        let ty = self.non_reference(declared);
        self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
        if self.ast.decls.get(d).kind().is_function() {
            self.diagnose_deleted_use(d, loc);
        }
        let nou = if self.in_unevaluated() { NonOdrUse::Unevaluated } else { NonOdrUse::None };
        let targs = targs.map(|l| self.resolved_written_arg_list_id(l));
        // The qualifier is kept so that a substitution rebuilds `&C::m`
        // (a local class of a function template) as qualified.
        let extra = (shadow.is_some() || nns.is_some() || targs.is_some())
            .then_some(DeclRefExtra { qualifier: nns, template_args: targs, found_decl: shadow });
        let e = self.builder().decl_ref(d, ty, loc, extra, nou, ExprFlags::NONE);
        if nns.is_some_and(|q| {
            self.nns_traverses_dependent_base_inherited(q, self.ast.decls.get(d).name())
        }) {
            self.ast.exprs.mark_type_dependent(e);
        }
        let error = !self.in_unevaluated() || self.kind_of(d) == DeclKind::CXXMethod;
        self.member_refs.insert(e, MemberRef { decl: d, error, qualified, begin: None });
        e
    }

    /// True if `b` is an implicit `this` and `decls` an overload set
    /// with a static member function.
    fn implicit_mixed_overload(&self, b: ExprId, decls: &[DeclId]) -> bool {
        let x = self.ignore_parens(b);
        self.ast.exprs.get(x).kind() == ExprKind::CXXThisExpr
            && self.ast.exprs.this_is_implicit(x)
            && (decls.len() > 1
                || decls.first().is_some_and(|&d| self.kind_of(d) == DeclKind::FunctionTemplate))
            && decls.iter().any(|&d| !self.is_instance_member(self.templated_or_self(d)))
    }

    /// True if `b` is an implicit `this` and `decls` an overload set of
    /// non-static member functions (clang builds an implicit-access
    /// `UnresolvedMemberExpr` for it, diagnosed without an object).
    fn implicit_overload_without_object(&self, b: ExprId, decls: &[DeclId]) -> bool {
        let x = self.ignore_parens(b);
        let implicit = self.ast.exprs.get(x).kind() == ExprKind::CXXThisExpr
            && self.ast.exprs.this_is_implicit(x);
        let overloaded = decls.len() > 1
            || decls.first().is_some_and(|&d| self.kind_of(d) == DeclKind::FunctionTemplate);
        implicit
            && overloaded
            && decls.iter().all(|&d| {
                let f = if self.kind_of(d) == DeclKind::FunctionTemplate {
                    self.templated_function(d)
                } else {
                    Some(d)
                };
                !f.is_some_and(|f| self.is_static_method(f))
            })
    }

    /// The members named `name` in the object's class `def`, or in the
    /// qualifier's class `look`, else the conversion function template
    /// specializations an `operator T` names there.
    fn member_lookup(
        &mut self,
        qual: Option<crate::using::Qualifier>,
        def: DeclId,
        look: DeclId,
        name: kiln_ast::names::DeclName,
        loc: Loc,
    ) -> crate::lookup::Found {
        let found = match qual {
            Some(q) => self.lookup_qualified_dn(q.ctx, name, LookupKind::Ordinary),
            None => self.lookup_in_class_dn(def, name, LookupKind::Ordinary),
        };
        match self.ast.names.view(name) {
            kiln_ast::names::DeclNameView::Conversion(to) if found.decls.is_empty() => {
                self.conversion_template_specs(look, to, loc).unwrap_or(found)
            }
            _ => found,
        }
    }

    /// A lookup of the conversion-function-id `name` that found nothing,
    /// as the qualified-id `C::operator T` (`qualifier` the class `C`) or
    /// unqualified in a member function of `*this`'s class: the conversion
    /// function template specializations it names there ([temp.mem]/6;
    /// `&S::operator int*`, `^^S::operator int*`). `found` otherwise.
    pub(crate) fn conversion_template_fallback(
        &mut self,
        found: crate::lookup::Found,
        qualifier: Option<DeclId>,
        name: kiln_ast::names::DeclName,
        loc: Loc,
    ) -> crate::lookup::Found {
        if !found.decls.is_empty() {
            return found;
        }
        let kiln_ast::names::DeclNameView::Conversion(to) = self.ast.names.view(name) else {
            return found;
        };
        let class = match qualifier {
            Some(q) if crate::overload::adl::is_class_kind(self.kind_of(q)) => q,
            None => match self.this_class() {
                Some((_, c)) => c,
                None => return found,
            },
            Some(_) => return found,
        };
        self.conversion_template_specs(class, to, loc).unwrap_or(found)
    }

    /// `e.operator T()` naming a specialization of a conversion function
    /// template ([temp.mem]/6): it is not found by name lookup; instead
    /// each conversion function template of class `c` itself whose
    /// deduction to `T` succeeds ([temp.deduct.conv]) contributes that
    /// specialization (clang `LookupDirect`, which does not search the
    /// bases for them). `None` when none does.
    fn conversion_template_specs(
        &mut self,
        c: DeclId,
        to: QualType,
        loc: Loc,
    ) -> Option<crate::lookup::Found> {
        if self.is_dependent_type(to) {
            return None;
        }
        let naming = self.ast.definition(c).unwrap_or(c);
        let mut specs = Vec::new();
        for ft in self.conversion_templates_of(naming) {
            if let Ok(s) = self.deduce_conversion(ft, to, None, loc)
                && !specs.contains(&s)
            {
                specs.push(s);
            }
        }
        (!specs.is_empty()).then(|| crate::lookup::Found {
            found: specs.clone(),
            decls: specs,
            naming: Some(naming),
            ..Default::default()
        })
    }

    /// clang `LookupResult::resolveKind` ignores an invalid declaration
    /// unless it is the only one left: a member function diagnosed as
    /// redefining a data member of its name ([basic.scope.scope]/4)
    /// leaves the name denoting the data member.
    fn drop_invalid_members(&self, found: &mut crate::lookup::Found) {
        let keep: Vec<bool> = found.decls.iter().map(|&d| !self.is_invalid_candidate(d)).collect();
        if found.decls.len() < 2 || keep.iter().all(|&k| k) || !keep.iter().any(|&k| k) {
            return;
        }
        let mut k = keep.iter();
        found.decls.retain(|_| k.next().copied().unwrap_or(true));
        if found.found.len() == keep.len() {
            let mut k = keep.iter();
            found.found.retain(|_| k.next().copied().unwrap_or(true));
        }
    }

    fn note_failed_member_lookup(&mut self, expr: ExprId, naming: DeclId, found: Option<DeclId>) {
        if self.ast.written_refs.subst_keys_on() && self.in_failed_attempt_scope() {
            self.note_last_naming(expr, naming);
            if let Some(found) = found {
                self.note_last_found(expr, found);
            }
        }
    }

    fn recover_member_lookup(&mut self, base: ExprId, loc: Loc, naming: DeclId) -> ExprId {
        self.recover_member_lookup_found(base, loc, naming, None)
    }

    fn recover_ambiguous_member(
        &mut self,
        base: ExprId,
        loc: Loc,
        naming: DeclId,
        decls: &[DeclId],
    ) -> ExprId {
        let err = self.recover_member_lookup(base, loc, naming);
        if decls
            .iter()
            .any(|&d| matches!(self.kind_of(d), DeclKind::FunctionTemplate | DeclKind::VarTemplate))
        {
            self.ovl.ambiguous_member_template = Some(err);
        }
        err
    }

    fn recover_member_lookup_found(
        &mut self,
        base: ExprId,
        loc: Loc,
        naming: DeclId,
        found: Option<DeclId>,
    ) -> ExprId {
        let expr = self.recover_err(&[base], loc);
        // The recovery expression has no qualifier or naming class of its
        // own. Pass the actual search context (and any found-but-unusable
        // declaration) to the failed attempt's row.
        self.note_failed_member_lookup(expr, naming, found);
        expr
    }

    #[allow(clippy::too_many_arguments, reason = "diagnostic operands for member type access")]
    fn diagnose_member_type_via_access(
        &mut self,
        base: ExprId,
        obj_ty: QualType,
        arrow: bool,
        name: kiln_ast::names::DeclName,
        m: DeclId,
        via: DeclId,
        naming: DeclId,
        loc: Loc,
    ) -> ExprId {
        let text = self.decl_name_str(name);
        let note = self
            .diag(DiagId::note_member_declared_named, self.ast.decls.get(m).loc())
            .arg(text.clone());
        let msg = self
            .diag(DiagId::sema_member_type_via_access, loc)
            .arg(text)
            .arg(self.ty_arg(obj_ty))
            .arg(u8::from(arrow))
            .with_note(note);
        self.emit(msg);
        self.recover_member_lookup_found(base, loc, naming, Some(via))
    }

    /// `base.name` / `base->name` once the object type is known
    /// ([expr.ref]/2-7): class member lookup in `def` (the object's
    /// complete class), ambiguity and access checks, then the access.
    /// `b` is the (decayed, for `->`) object expression.
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn member_access(
        &mut self,
        base: ExprId,
        b: ExprId,
        obj_ty: QualType,
        def: DeclId,
        arrow: bool,
        name: kiln_ast::names::DeclName,
        qual: Option<crate::using::Qualifier>,
        loc: Loc,
    ) -> ExprId {
        self.member_access_in(base, b, obj_ty, def, arrow, name, qual, None, None, loc)
    }

    /// [`Self::member_access`] with an optional non-dependent base class
    /// `bound_base` that an unqualified member reference bound to at template
    /// definition time (`[temp.dep.type]`, WP-4802): lookup searches
    /// `bound_base` rather than `def` so dependent bases cannot shadow or
    /// conflict with it, while keeping `qual = None` (preserving virtual
    /// dispatch) and `naming = def`.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the operands of a member access"
    )]
    pub(crate) fn member_access_in(
        &mut self,
        base: ExprId,
        b: ExprId,
        obj_ty: QualType,
        def: DeclId,
        arrow: bool,
        name: kiln_ast::names::DeclName,
        qual: Option<crate::using::Qualifier>,
        bound_base: Option<DeclId>,
        pre_found: Option<crate::lookup::Found>,
        loc: Loc,
    ) -> ExprId {
        // `e.N::m` ([expr.ref]/4, [basic.lookup.qual]/1): `m` is looked
        // up in the qualifier's scope, which must be the object's class
        // or one of its bases.
        let search_def = bound_base.unwrap_or(def);
        let look = qual.map_or(search_def, |q| q.ctx);
        let mut found = if let Some(mut f) = pre_found {
            if qual.is_none() {
                f.naming = Some(def);
            } else if f.naming.is_none() {
                f.naming = Some(look);
            }
            f
        } else {
            self.declare_implicit_named(look, name);
            self.member_lookup(qual, search_def, look, name, loc)
        };
        self.drop_invalid_members(&mut found);
        if self.diagnose_member_ambiguity(&found, name, loc) {
            return self.recover_ambiguous_member(base, loc, look, &found.decls);
        }
        let Some(&m) = found.decls.first() else {
            // The class is named without the object's cv-qualifiers
            // (clang prints the record, `in 'It'` for a `const It&`).
            let desc = if let Some(q) = qual {
                self.qualifier_desc(q.ctx)
            } else {
                let t = self.ast.types.unqualified(obj_ty);
                self.ty_arg(t)
            };
            let msg =
                self.diag(DiagId::sema_no_member, loc).arg(self.decl_name_str(name)).arg(desc);
            self.emit(msg);
            return self.recover_member_lookup(base, loc, look);
        };
        if let Some(q) = qual
            && !self.qualifier_names_base(q.ctx, def)
        {
            if self.implicit_overload_without_object(b, &found.decls) {
                // clang's `DiagnoseQualifiedMemberReference` of an
                // implicit-access overload set (`B::f()` through a
                // dependent base that is not `B`): `diagnoseInstanceReference`.
                let end = self.token_end(loc).unwrap_or(loc);
                let msg = self
                    .diag(DiagId::sema_member_call_without_object, loc)
                    .range(kiln_source::Span::new(q.loc, end));
                self.emit(msg);
                return self.recover_err(&[base], loc);
            }
            if !self.implicit_mixed_overload(b, &found.decls) {
                // clang's `CheckQualifiedMemberReference`.
                let msg = self
                    .diag(DiagId::sema_qualified_member_of_unrelated, loc)
                    .arg(format!("'{}'", self.qualified_decl_name(m)))
                    .arg(self.ty_arg(obj_ty));
                self.emit(msg);
                let via = found.found.first().copied().unwrap_or(m);
                return self.recover_member_lookup_found(
                    base,
                    loc,
                    found.naming.unwrap_or(look),
                    Some(via),
                );
            }
            // clang's `CheckQualifiedMemberReference`: an implicit member
            // reference that finds a static member is not an error.
            // `B::f(…)` in a member of a class template with a dependent
            // base was kept as `this->B::f` until `B` was known not to be
            // a base; it stays the implicit member set (clang's
            // implicit-access `UnresolvedMemberExpr`), so the call
            // resolves it against `*this`: a static winner is named
            // without an object, while a non-static candidate is not
            // viable for the object argument ("no matching member
            // function", WP-788; [class.mfct.non.static]/2,
            // [over.match.funcs]/4).
        }
        let nns = qual.map(|q| q.nns);
        if found.decls.len() > 1 || self.kind_of(m) == DeclKind::FunctionTemplate {
            if self.placeholder_ambiguity(&found.decls) {
                // [basic.scope.scope]/5 (P2169): several members `_`.
                let text = self.decl_name_str(name);
                self.diagnose_placeholder_ambiguity(text, &found.decls, true, loc);
                return self.recover_err(&[base], loc);
            }
            if !self.is_member_overload_set(&found.decls) {
                // Valid declarations of one name that are not all member
                // functions (or their templates), such as an unscoped
                // enumerator declared after member functions of its name:
                // [basic.lookup.general]/4, clang's `AmbiguousReference`
                // (WP-929, WP-1738).
                self.diagnose_ambiguous_reference(name, &found.decls, false, loc);
                return self.recover_err(&[base], loc);
            }
            // spec/sema-overload.md §2.3: resolved by the call.
            let naming = if bound_base.is_some() { def } else { found.naming.unwrap_or(look) };
            let set = crate::overload::OvlMember {
                name,
                decls: found.decls.clone(),
                found: (0..found.decls.len())
                    .map(|i| found.found.get(i).copied().unwrap_or(found.decls[i]))
                    .collect(),
                naming,
                obj_ty,
                def,
                base: b,
                arrow,
                nns,
                // An instantiated implicit `this->f` stays implicit
                // (a static winner is a `DeclRefExpr`, [over.over]).
                implicit: self.ast.exprs.get(base).kind() == ExprKind::CXXThisExpr
                    && self.ast.exprs.this_is_implicit(base),
                targs: None,
            };
            return self.build_member_overload(set, loc);
        }
        if crate::lookup::is_type_kind(self.kind_of(m)) {
            let via = found.found.first().copied().unwrap_or(m);
            let naming = if bound_base.is_some() { def } else { found.naming.unwrap_or(look) };
            return self
                .diagnose_member_type_via_access(base, obj_ty, arrow, name, m, via, naming, loc);
        }
        // A name found in an enumeration qualifier (`d.E::e`) has no
        // naming class and no access check, as for `B::E::e` (clang's
        // `LookupQualifiedName` names only a class).
        let naming = if bound_base.is_some() { def } else { found.naming.unwrap_or(look) };
        let via = found.found.first().copied().unwrap_or(m);
        if found.naming.is_some() || self.kind_of(look) != DeclKind::Enum {
            self.check_member_access(via, naming, Some(def), loc);
        }
        // clang `DiagnoseUseOfDecl` in `BuildMemberReferenceExpr`.
        self.diagnose_deprecated(m, loc);
        self.check_sve_use(m, loc);
        let _ = self.check_long_double_use(m, loc);
        if self.kind_of(m) == DeclKind::VarTemplate {
            let at = (b, obj_ty, def, arrow, nns);
            return self.member_var_template_set(name, m, via, naming, at, loc);
        }
        let r = self.member_of_object(b, obj_ty, def, arrow, m, found.shadow(0), nns, loc);
        if found.naming.is_some() || self.kind_of(look) != DeclKind::Enum {
            self.note_last_naming(r, naming);
        }
        r
    }

    /// `x.v<args>` naming a static data member template ([temp.names]/3,
    /// [expr.ref]/6.1): held as the one-member set `set` until its
    /// template arguments name the specialization
    /// ([`Sema::act_on_member_template_args`]).
    /// `at` is the object operand, its type and class, `->` and the
    /// member's nested-name-specifier.
    fn member_var_template_set(
        &mut self,
        name: kiln_ast::names::DeclName,
        m: DeclId,
        via: DeclId,
        naming: DeclId,
        at: (ExprId, QualType, DeclId, bool, Option<kiln_ast::NnsId>),
        loc: Loc,
    ) -> ExprId {
        let (base, obj_ty, def, arrow, nns) = at;
        let set = crate::overload::OvlMember {
            name,
            decls: vec![m],
            found: vec![via],
            naming,
            obj_ty,
            def,
            base,
            arrow,
            nns,
            implicit: false,
            targs: None,
        };
        self.build_member_overload(set, loc)
    }

    /// The member variable template-id `x<targs>` of the member access
    /// `x` naming the static data member template `t` with arguments
    /// that are not dependent: the specialization, a static data member
    /// of the object's class (clang `BuildMemberReferenceExpr` →
    /// `CheckVarTemplateId`).
    pub(crate) fn member_var_template_id(
        &mut self,
        x: ExprId,
        targs: kiln_ast::ids::ArgListId,
    ) -> ExprId {
        let loc = self.ast.exprs.get(x).loc();
        let Some(m) = self.ovl.members.remove(&x) else { return x };
        let written = self.ast.types.args(targs).to_vec();
        let locs = std::mem::take(&mut self.templ.arg_locs);
        let tmpl = self.ast.first(m.decls[0]);
        let Ok(conv) = self.check_template_args(tmpl, &written, &locs, loc) else {
            return self.recover_err(&[m.base], loc);
        };
        if conv.by_address {
            self.discard_resolved_nttp_exprs(&written);
            let args = self.by_address_written_list(targs);
            let base = if m.arrow { self.arrow_chain_object(m.base) } else { m.base };
            return self.builder().dependent_member(
                Some(base),
                m.arrow,
                m.name,
                false,
                m.nns,
                Some(args),
                loc,
            );
        }
        let Ok(v) = self.var_spec_for_converted(tmpl, conv, &written, loc) else {
            return self.recover_err(&[m.base], loc);
        };
        // The specialization is named through the template lookup found
        // (or its using-shadow), as a member function template's is
        // (`finish_member_winner`) and a variable template-id's
        // `DeclRefExpr` (spec/ast.md §18.4: `found`).
        let found = m.found.first().copied().unwrap_or(m.decls[0]);
        let r = self.member_of_object(m.base, m.obj_ty, m.def, m.arrow, v, Some(found), m.nns, loc);
        // The access keeps its arguments as written (WP-2724), as a member
        // function template's does: in a template, substitution names the
        // member again by its name ([temp.names]/3); everywhere, clients
        // read the template-id (clang's `MemberExpr` template arguments).
        if self.ast.exprs.get(r).kind() == ExprKind::MemberExpr {
            self.keep_member_template_args(r, targs);
        } else {
            self.discard_resolved_nttp_exprs(&written);
        }
        self.note_last_naming(r, m.naming);
        r
    }

    /// A member access `x` naming a static data member template with no
    /// template arguments after it ([temp.names]/1; clang's
    /// `err_template_member_noparams`).
    pub fn act_on_member_without_template_args(&mut self, x: ExprId) -> ExprId {
        let Some(e) = self.member_overload(x) else { return x };
        let Some(m) = self.ovl.members.get(&e) else { return x };
        if m.targs.is_some() || self.kind_of(m.decls[0]) != DeclKind::VarTemplate {
            return x;
        }
        let (d, base) = (m.decls[0], m.base);
        let loc = self.ast.exprs.get(e).loc();
        let _ = self.ovl.members.remove(&e);
        self.missing_template_args(d, "variable template", None, loc);
        self.recover_err(&[base], loc)
    }

    /// True if qualifier context `ctx` names class `def` or one of its
    /// bases ([expr.ref]/4: a qualified member of the object's class).
    /// An unscoped enumeration qualifier stands for its class: `d.E::e`
    /// names an enumerator that is a member of `E`'s class ([class.mem]/3;
    /// clang's `CheckQualifiedMemberReference` uses the member's
    /// non-transparent context).
    pub(crate) fn qualifier_names_base(&self, ctx: DeclId, def: DeclId) -> bool {
        let ctx = self.enum_qualifier_class(ctx);
        self.kind_of(ctx) == DeclKind::CXXRecord
            && (self.ast.first(ctx) == self.ast.first(def) || is_derived_from(self, def, ctx))
    }

    /// `ctx`, or the context of the unscoped enumeration `ctx` (its
    /// enumerators are members of that class, [class.mem]/3).
    fn enum_qualifier_class(&self, mut ctx: DeclId) -> DeclId {
        while self.kind_of(ctx) == DeclKind::Enum
            && self.ast.is_transparent(self.ast.definition(ctx).unwrap_or(ctx))
            && let Some(p) = self.ast.decls.get(ctx).ctx()
        {
            ctx = p;
        }
        ctx
    }

    /// `base.~name` / `base->~name` ([expr.ref]/1 with a destructor name,
    /// [expr.prim.id.dtor]): `name` is looked up as a type in the object's
    /// class and then in the context of the expression
    /// ([basic.lookup.unqual]/6 for `~`). On a class object it names the
    /// destructor (a `MemberExpr` naming `~A`); on a scalar or a dependent
    /// object it is a `CXXPseudoDestructorExpr` (clang's
    /// `ActOnPseudoDestructorExpr`). `tilde` is the `~`, `loc` the name,
    /// `op_loc` the `.`/`->` (WP-121).
    pub fn act_on_member_destructor(
        &mut self,
        base: ExprId,
        name: kiln_source::symbol::Symbol,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        // The type-name after `~`: in the object's class, then here.
        let in_class = if let Some(d) = obj.def {
            let found = self.lookup_in_class(d, name, LookupKind::Ordinary);
            if self.diagnose_dtor_type_ambiguity(&found, name, false, loc) {
                return self.recover_err(&[obj.base], loc);
            }
            self.type_named_by(&found).map(|(ty, td)| {
                let shadow = self.found_using_shadow(&found, td);
                (ty, td, shadow, DtorLookupOrigin::InObjectClass)
            })
        } else {
            None
        };
        let named = if let Some(x) = in_class {
            Some(x)
        } else {
            let found = self.lookup_name(name, LookupKind::Ordinary);
            if self.diagnose_dtor_type_ambiguity(&found, name, true, loc) {
                return self.recover_err(&[obj.base], loc);
            }
            self.type_named_by(&found).map(|(ty, td)| {
                let shadow = self.found_using_shadow(&found, td);
                (ty, td, shadow, DtorLookupOrigin::Lexical)
            })
        };
        let named = named.map(|(ty, td, shadow, origin)| {
            let (ty, td) = self.injected_named(Some((ty, td))).unwrap_or((ty, td));
            (ty, td, shadow, origin)
        });
        let Some((destroyed, td, shadow, origin)) = named else {
            let text = self.ast.symbols().as_str(name).to_owned();
            let msg = if self.ast.types.is_dependent(obj.ty) {
                // Looked up in the object's class at instantiation
                // ([basic.lookup.qual.general]/4; clang keeps the
                // identifier in the `CXXPseudoDestructorExpr`).
                return self.dependent_destructor_name(obj, name, loc, op_loc);
            } else if obj.def.is_some() {
                self.diag(DiagId::sema_dtor_name_undeclared, loc).arg(text)
            } else {
                self.diag(DiagId::sema_pseudo_dtor_not_type, loc).arg(text).arg(self.ty_arg(obj.ty))
            };
            self.emit(msg);
            return self.recover_err(&[obj.base], loc);
        };
        // clang's destructor name starts at the `~` (`GetNameFromUnqualifiedId`):
        // a use of a deleted destructor is diagnosed there.
        let name_loc = if tilde.is_valid() { tilde } else { loc };
        let e = self.finish_member_destructor(
            obj,
            destroyed,
            Some(td),
            DtorQual::None,
            loc,
            name_loc,
            op_loc,
        );
        self.note_dtor_lookup(e, destroyed, shadow, origin);
        e
    }

    /// `p->~N()` on a dependent object where `N` names no type yet: a
    /// `CXXPseudoDestructorExpr` keeping the identifier
    /// ([`kiln_ast::templates::TemplateTables::pseudo_dtor_name`]).
    fn dependent_destructor_name(
        &mut self,
        obj: DtorObject,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let e =
            self.builder().pseudo_destructor_q(obj.b, obj.arrow, false, QualType::DEPENDENT, loc);
        let _ = self.ast.templates.pseudo_dtor_name.insert(e, name);
        if op_loc != loc {
            let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
        }
        e
    }

    /// `p->S::F::~Q()` / `p->N::~Q()` on a dependent object (or with a
    /// dependent qualifier) whose `Q` is found nowhere at the definition:
    /// [`Sema::dependent_destructor_name`] keeping the written qualifier
    /// (`expr_nns`, at `expr_begin`) and the first type-name `F`
    /// (`pseudo_dtor_first`), so that the lookup of
    /// [basic.lookup.qual.general]/4 is made again at instantiation
    /// ([`Sema::act_on_dependent_destructor_name_late`]; clang's
    /// `TransformCXXPseudoDestructorExpr` → `getDestructorName` with the
    /// substituted scope).
    fn dependent_qualified_destructor_name(
        &mut self,
        obj: DtorObject,
        qual: Option<crate::using::Qualifier>,
        first: Option<(QualType, Loc)>,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let e = self.dependent_destructor_name(obj, name, loc, op_loc);
        if let Some(q) = qual {
            let _ = self.ast.templates.expr_nns.insert(e, q.nns);
            let _ = self.ast.templates.expr_begin.insert(e, q.loc);
        }
        if let Some(f) = first {
            let _ = self.ast.templates.pseudo_dtor_first.insert(e, f);
        }
        e
    }

    /// The instantiation of [`Sema::dependent_qualified_destructor_name`]
    /// with the substituted qualifier `qual` and first type-name `first`.
    /// Without `F` the qualified destructor member is formed again
    /// ([`Sema::act_on_member_destructor_q`]). With `F`, `Q` is looked up
    /// in `S` (4.2), in the class `F` names (as at the definition), and in
    /// the object's class (4.3), then checked with `F` against the object
    /// as clang's `RebuildCXXPseudoDestructorExpr`.
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub(crate) fn act_on_dependent_destructor_name_late(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        first: Option<(QualType, Loc)>,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let Some((f, floc)) = first else {
            let Some(q) = qual else {
                return self.act_on_member_destructor_late(base, name, loc, op_loc, arrow);
            };
            return self.member_destructor_in(base, q, name, loc, loc, op_loc, arrow);
        };
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        if self.ast.types.is_dependent(obj.ty)
            || self.is_dependent_type(f)
            || qual.is_some_and(|q| self.is_dependent_ctx(q.ctx))
        {
            return self.dependent_qualified_destructor_name(
                obj,
                qual,
                Some((f, floc)),
                name,
                loc,
                op_loc,
            );
        }
        let in_class = |s: &Self, d: Option<DeclId>| {
            let found = s.lookup_in_class(d?, name, LookupKind::Ordinary);
            s.type_named_by(&found)
        };
        let f_def = self.ast.types.as_record(f).and_then(|d| self.ast.definition(d));
        let named = qual
            .and_then(|q| {
                let found = self.lookup_qualified(q.ctx, name, LookupKind::Ordinary);
                self.type_named_by(&found)
            })
            .or_else(|| in_class(self, f_def))
            .or_else(|| in_class(self, obj.def));
        let Some((destroyed, td)) = self.injected_named(named) else {
            let text = self.ast.symbols().as_str(name).to_owned();
            let msg = self.diag(DiagId::sema_dtor_name_undeclared, loc).arg(text);
            self.emit(msg);
            if let Some(naming) = qual.map(|q| q.ctx).or(f_def).or(obj.def) {
                return self.recover_member_lookup(obj.base, loc, naming);
            }
            return self.recover_err(&[obj.base], loc);
        };
        self.mark_type_referenced(td);
        let e = self.pseudo_destructor_first_in(obj, (f, floc), destroyed, loc, op_loc);
        if self.is_err_expr(e)
            && let Some(naming) = qual.map(|q| q.ctx).or(f_def).or(obj.def)
        {
            self.note_failed_member_lookup(e, naming, Some(td));
        }
        e
    }

    /// The instantiation of [`Sema::dependent_destructor_name`]: `~name`
    /// looked up in the class of the substituted object `base` only
    /// (clang `getDestructorName` without a scope), as
    /// [`Sema::act_on_member_destructor`] otherwise.
    pub(crate) fn act_on_member_destructor_late(
        &mut self,
        base: ExprId,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        if self.ast.types.is_dependent(obj.ty) {
            return self.dependent_destructor_name(obj, name, loc, op_loc);
        }
        let mut found_decl = None;
        let named = match obj.def {
            Some(d) => {
                let found = self.lookup_in_class(d, name, LookupKind::Ordinary);
                if self.diagnose_member_ambiguity(
                    &found,
                    kiln_ast::names::DeclName::ident(name),
                    loc,
                ) {
                    return self.recover_member_lookup(obj.base, loc, d);
                }
                found_decl = found.found.first().copied().or_else(|| found.decls.first().copied());
                self.type_named_by(&found)
            }
            None => None,
        };
        let named = self.injected_named(named);
        let Some((destroyed, td)) = named else {
            let text = self.ast.symbols().as_str(name).to_owned();
            // clang `getDestructorName` finds nothing in any object type.
            let msg = self.diag(DiagId::sema_dtor_name_undeclared, loc).arg(text);
            self.emit(msg);
            if let Some(def) = obj.def {
                return self.recover_member_lookup_found(obj.base, loc, def, found_decl);
            }
            return self.recover_err(&[obj.base], loc);
        };
        let e = self.finish_member_destructor(
            obj,
            destroyed,
            Some(td),
            DtorQual::None,
            loc,
            loc,
            op_loc,
        );
        if self.is_err_expr(e)
            && let Some(def) = obj.def
        {
            self.note_failed_member_lookup(e, def, found_decl.or(Some(td)));
        }
        e
    }

    /// `p->~C<args>()` on a dependent object where `C` names no template
    /// at the definition: `~C` is a member-qualified name looked up in
    /// the object's class at instantiation ([basic.lookup.qual.general]/2,
    /// /4.4), so it is kept with its arguments (the identifier as
    /// [`Sema::dependent_destructor_name`], the arguments in `expr_targs`;
    /// WP-1173). `None` when the object is not dependent: the caller
    /// diagnoses the name as before.
    pub fn act_on_dependent_destructor_template(
        &mut self,
        base: ExprId,
        arrow: bool,
        name: kiln_source::symbol::Symbol,
        args: &[kiln_ast::types::TemplateArg],
        loc: Loc,
        op_loc: Loc,
    ) -> Option<ExprId> {
        if self.is_err_expr(base) {
            return None;
        }
        let bt = self.ety(base);
        let obj = if arrow { self.ast.types.pointee(bt) } else { Some(bt) };
        if !self.ast.types.is_dependent(obj.unwrap_or(bt)) {
            return None;
        }
        let obj = self.destructor_object(base, loc, op_loc, arrow).ok()?;
        let e = self.dependent_destructor_name(obj, name, loc, op_loc);
        let l = self.ast.types.arg_list(args);
        let _ = self.ast.templates.expr_targs.insert(e, l);
        Some(e)
    }

    /// The instantiation of [`Sema::act_on_dependent_destructor_template`]:
    /// `C` looked up as a class template in the substituted object's
    /// class only, then `~C<args>` as written there.
    pub(crate) fn act_on_member_destructor_template_late(
        &mut self,
        base: ExprId,
        name: kiln_source::symbol::Symbol,
        args: kiln_ast::ids::ArgListId,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        use crate::decl::NameClass;
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        if self.ast.types.is_dependent(obj.ty) {
            let e = self.dependent_destructor_name(obj, name, loc, op_loc);
            let _ = self.ast.templates.expr_targs.insert(e, args);
            return e;
        }
        let class = match obj.def {
            Some(d) => self.classify_name(name, Some(d)),
            None => NameClass::Undeclared,
        };
        if let NameClass::TypeTemplate(t) = class {
            let tn = self.template_name_for(t);
            let list = self.ast.types.args(args).to_vec();
            return match self.act_template_id(tn, &list, loc, loc) {
                Ok(crate::templ::actions::TemplateIdRef::Type(ty)) => {
                    let e = self.act_on_member_destructor_type_q(
                        obj.base, None, ty, loc, loc, op_loc, arrow,
                    );
                    if self.is_err_expr(e)
                        && let Some(def) = obj.def
                    {
                        self.note_failed_member_lookup(e, def, Some(t));
                    }
                    e
                }
                _ => match obj.def {
                    Some(def) => self.recover_member_lookup_found(obj.base, loc, def, Some(t)),
                    None => self.recover_err(&[obj.base], loc),
                },
            };
        }
        self.diagnose_destructor_non_template(obj.base, arrow, false, class, name, loc);
        match obj.def {
            Some(def) => self.recover_member_lookup(obj.base, loc, def),
            None => self.recover_err(&[obj.base], loc),
        }
    }

    /// The first type-name `F` and the dependent prefix `S` of a
    /// qualifier `q` = `S::F::` in `p->S::F::~Q<args>()` on a dependent
    /// object `p`: `Q` is then looked up in `S` at instantiation
    /// ([basic.lookup.qual.general]/4.2; clang's `ActOnTemplateName`
    /// makes `S::template Q` a dependent template name), so the
    /// template-id is not classified at the definition (WP-1192).
    pub fn dependent_destructor_prefix(
        &self,
        base: ExprId,
        arrow: bool,
        q: crate::using::Qualifier,
    ) -> Option<(kiln_ast::ids::NnsId, QualType)> {
        use kiln_ast::types::{Nns, TypeFlags};
        if !self.is_dependent_member_object(base, arrow) {
            return None;
        }
        let Nns::Type { prefix: Some(p), ty, .. } = self.ast.types.nns_view(q.nns) else {
            return None;
        };
        self.ast.types.nns_flags(p).intersects(TypeFlags::DEPENDENT).then_some((p, ty))
    }

    /// `p->S::F::~Q<args>()` on a dependent object with a dependent
    /// prefix `S` ([`Sema::dependent_destructor_prefix`] gives `(S, F)`):
    /// a qualified `CXXPseudoDestructorExpr` destroying the dependent
    /// `S::template Q<args>` with first type-name `F`, as clang's
    /// `ActOnPseudoDestructorExpr` with a `FirstTypeName`. At
    /// instantiation both are substituted (a member-qualified `S` looked
    /// up in the object's class) and checked against the object
    /// (`rebuild_pseudo_destructor_first`; clang's
    /// `RebuildCXXPseudoDestructorExpr`). The destructor member is
    /// diagnosed at the qualifier `q.loc` (`expr_begin`: clang's location
    /// of the destroyed type), the template-name at `loc` (WP-1192).
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub fn act_on_dependent_qualified_destructor_template(
        &mut self,
        base: ExprId,
        arrow: bool,
        q: crate::using::Qualifier,
        (prefix, first): (kiln_ast::ids::NnsId, QualType),
        name: kiln_source::symbol::Symbol,
        args: &[kiln_ast::types::TemplateArg],
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let l = self.ast.types.arg_list(args);
        let destroyed =
            self.ast.types.dependent_template_specialization(TagKeyword::None, prefix, name, l);
        self.dependent_prefix_pseudo_destructor(&obj, q, first, destroyed, loc, op_loc)
    }

    /// The pseudo-destructor of [`Sema::act_on_dependent_qualified_destructor_template`]
    /// destroying `destroyed` (`S::template Q<args>` or `S::Q`) with first
    /// type-name `first` of the qualifier `q`.
    fn dependent_prefix_pseudo_destructor(
        &mut self,
        obj: &DtorObject,
        q: crate::using::Qualifier,
        first: QualType,
        destroyed: QualType,
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let e = self.builder().pseudo_destructor_q(obj.b, obj.arrow, true, destroyed, loc);
        if op_loc != loc {
            let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
        }
        let _ = self.ast.templates.pseudo_dtor_first.insert(e, (first, q.loc));
        let _ = self.ast.templates.expr_begin.insert(e, q.loc);
        e
    }

    /// True if a member access on `base` that continues `type-name :: ~`
    /// is a pseudo-destructor-name ([expr.prim.id.dtor]/2): the object is
    /// not of class type, or is dependent. On a class object the
    /// nested-name-specifier is an ordinary qualifier ([expr.ref]/4;
    /// clang's `MayBePseudoDestructor` from `ActOnStartCXXMemberReference`).
    pub fn may_be_pseudo_destructor(&self, base: ExprId, arrow: bool) -> bool {
        if self.is_err_expr(base) {
            return false;
        }
        let bt = self.ety(base);
        let obj = if !arrow {
            bt
        } else if let Some(p) = self.ast.types.pointee(bt) {
            p
        } else {
            return self.ast.types.is_dependent(bt);
        };
        self.ast.types.is_dependent(obj) || self.ast.types.as_record(obj).is_none()
    }

    /// True if the object of a member access on `base` (its pointee for
    /// `arrow`) has a dependent type.
    pub fn is_dependent_member_object(&self, base: ExprId, arrow: bool) -> bool {
        if self.is_err_expr(base) {
            return false;
        }
        let bt = self.ety(base);
        let obj = if arrow { self.ast.types.pointee(bt) } else { Some(bt) };
        obj.map_or_else(|| self.ast.types.is_dependent(bt), |o| self.ast.types.is_dependent(o))
    }

    /// A qualified destructor name in a member access
    /// ([expr.prim.id.dtor], [basic.lookup.qual.general]/4):
    ///
    /// - `x.N::~Q` on a class object (`first` is `None`; `qual` is `N`, the
    ///   whole nested-name-specifier): `Q` is looked up in `N`, then in the
    ///   object's class, then here; the result names the destructor of
    ///   that class as a member of `N` ([expr.ref]/4), so `N` must be the
    ///   object's class or a base, and the call is not virtual
    ///   ([class.virtual]/16).
    /// - `p->S::F::~Q` / `p->F::~Q` on a scalar or dependent object
    ///   (`first` is `F`, `qual` the prefix `S` if any): `F` and `Q` are
    ///   looked up in `S` when present, else here, and both must name the
    ///   object's type (clang's `ActOnPseudoDestructorExpr` with a
    ///   `FirstTypeName`).
    ///
    /// `tilde` is the `~`, `loc` the name after it, `op_loc` the `.`/`->`.
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub fn act_on_member_destructor_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        first: Option<(kiln_source::symbol::Symbol, Loc)>,
        name: kiln_source::symbol::Symbol,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let Some(first) = first else {
            let Some(q) = qual else {
                return self.act_on_member_destructor(base, name, tilde, loc, op_loc, arrow);
            };
            return self.member_destructor_in(base, q, name, tilde, loc, op_loc, arrow);
        };
        self.pseudo_destructor_named(
            base,
            qual,
            (first.0, first.1, None),
            PseudoDtorName::Ident(name),
            tilde,
            loc,
            op_loc,
            arrow,
        )
    }

    /// `p->S::F::~Q()` / `p->F::~Q<args>()` / `p->F<args>::~Q()` on a
    /// scalar or dependent object ([expr.prim.id.dtor]/2,
    /// [basic.lookup.qual.general]/4) where `F` (`first_ty`) or `Q`
    /// (`destroyed`, else the identifier `name`) is a
    /// simple-template-id formed by the parser after
    /// [`Sema::classify_pseudo_destructor_template`]; both must name the
    /// object's type as in [`Sema::act_on_member_destructor_q`]
    /// (WP-1155). `first` is `F`'s template-name and location.
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub fn act_on_pseudo_destructor_type_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        first: (kiln_source::symbol::Symbol, Loc),
        first_ty: Option<QualType>,
        name: kiln_source::symbol::Symbol,
        destroyed: Option<QualType>,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let q = destroyed.map_or(PseudoDtorName::Ident(name), |t| PseudoDtorName::Type(t, name));
        self.pseudo_destructor_named(
            base,
            qual,
            (first.0, first.1, first_ty),
            q,
            tilde,
            loc,
            op_loc,
            arrow,
        )
    }

    /// The type the first type-name `F` of a pseudo-destructor-name
    /// `p->[S::]F::~Q` names, looked up as
    /// [`Sema::act_on_member_destructor_q`] looks it up (in `S`, else
    /// where the expression is; the typename-specifier `S::F` for a
    /// dependent `S`, or for an `F` that only the `S` of the class of
    /// `object`, an expression and whether the access is an arrow, can
    /// have), for the written-reference table (spec/ast.md §18.4). `None`
    /// when it names no type (diagnosed by the access).
    pub fn pseudo_destructor_first_type(
        &mut self,
        qual: Option<crate::using::Qualifier>,
        fname: kiln_source::symbol::Symbol,
        object: (ExprId, bool),
    ) -> Option<QualType> {
        if let Some(sq) = qual
            && self.is_dependent_ctx(sq.ctx)
        {
            return Some(self.ast.types.dependent_name(TagKeyword::None, sq.nns, fname));
        }
        let found = match qual {
            Some(q) => self.lookup_qualified(q.ctx, fname, LookupKind::Ordinary),
            None => self.lookup_name(fname, LookupKind::Ordinary),
        };
        let named = self.type_named_by(&found);
        let ty = self.injected_named(named).map(|(t, _)| t);
        if ty.is_none()
            && let Some(sq) = qual
            && let Some(nns) = self.dtor_dependent_chain(object, sq.nns)
        {
            return Some(self.ast.types.dependent_name(TagKeyword::None, nns, fname));
        }
        ty
    }

    /// The qualifier `S` (`nns`) of `x.S::Only::~Only()` as a dependent one,
    /// if the class of `object` can have an `S` with an `Only`, which the
    /// `S` found here has not ([`Sema::dtor_qualifier_open`]).
    fn dtor_dependent_chain(
        &mut self,
        object: (ExprId, bool),
        nns: kiln_ast::NnsId,
    ) -> Option<kiln_ast::NnsId> {
        if !self.dtor_qualifier_open(object, nns) {
            return None;
        }
        self.dependent_member_chain(nns)
    }

    /// The template-name `name` of `~name<args>` in a pseudo-destructor
    /// name `p->[S::]F::~name<args>` ([basic.lookup.qual.general]/4.2-4.4):
    /// looked up in `S` when present (4.2), else where the expression is
    /// (4.3: as if `~name` replaced `F`, whose object type is no class
    /// here). A dependent `S` is handled by the parser (the template-id
    /// is then `S::template name<args>`). A template found only where the
    /// expression is, not in `S`, is clang's typo correction "no template
    /// named 'A' in namespace 'N'; did you mean simply 'A'?" and is used
    /// (`p->N::I::~A<int>()`), diagnosed at the qualifier.
    pub fn classify_pseudo_destructor_template(
        &mut self,
        qual: Option<crate::using::Qualifier>,
        name: kiln_source::symbol::Symbol,
    ) -> crate::decl::NameClass {
        use crate::decl::NameClass;
        let class = self.classify_name(name, qual.map(|q| q.ctx));
        let Some(q) = qual else { return class };
        if !matches!(class, NameClass::Undeclared) {
            return class;
        }
        let here = self.classify_name(name, None);
        let NameClass::TypeTemplate(t) = here else { return class };
        let text = self.ast.symbols().as_str(name).to_owned();
        // clang reports at the qualifier and notes an alias template at
        // its `using`.
        let note = self
            .diag(DiagId::note_entity_declared_here, self.typo_note_loc(t))
            .arg(format!("'{text}'"));
        // A dependent qualifier prints as written (`'N::C<X>'`).
        let desc = if self.is_dependent_ctx(q.ctx) {
            let n = self.nns_str(q.nns);
            format!("'{}'", n.strip_suffix("::").unwrap_or(&n))
        } else {
            self.qualifier_desc(q.ctx)
        };
        let msg = self
            .diag(DiagId::sema_no_member_template_suggest, q.loc)
            .arg(text.clone())
            .arg(desc)
            .arg(text)
            .with_note(note);
        self.emit(msg);
        here
    }

    /// `p->S::F::~name<args>` where `name` (classified as `class` by
    /// [`Sema::classify_pseudo_destructor_template`]) names no type
    /// template: clang's "use of undeclared 'name'" or "'name' does not
    /// refer to a template" with the non-template note.
    pub fn diagnose_pseudo_destructor_non_template(
        &mut self,
        class: crate::decl::NameClass,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) {
        use crate::decl::NameClass;
        let text = self.ast.symbols().as_str(name).to_owned();
        let msg = match class {
            NameClass::Type(_, d) | NameClass::Value(d) | NameClass::Namespace(d) => {
                let at = self.ast.decls.get(d).loc();
                self.diag(DiagId::sema_does_not_refer_to_template, loc)
                    .arg(text)
                    .with_note(self.diag(DiagId::note_declared_non_template, at))
            }
            NameClass::Undeclared | NameClass::UndeclaredTemplate => {
                self.diag(DiagId::sema_undeclared_use, loc).arg(text)
            }
            _ => self.diag(DiagId::sema_dtor_name_not_template, loc).arg(text),
        };
        self.emit(msg);
    }

    /// The common part of [`Sema::act_on_member_destructor_q`] with a
    /// first type-name `F` and [`Sema::act_on_pseudo_destructor_type_q`].
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    #[allow(clippy::too_many_lines, reason = "one check per type-name")]
    fn pseudo_destructor_named(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        (fname, floc, fty): (kiln_source::symbol::Symbol, Loc, Option<QualType>),
        q: PseudoDtorName,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let scope = qual.map(|q| q.ctx);
        if let Some(sq) = qual
            && self.is_dependent_ctx(sq.ctx)
        {
            // `p->T::Inner::~Inner()`: `F` and `Q` are both looked up in
            // the dependent `S` at instantiation (4.2), as the
            // typename-specifiers `S::F` and `S::Q` (WP-1155).
            let first = fty.unwrap_or_else(|| {
                let t = self.ast.types.dependent_name(TagKeyword::None, sq.nns, fname);
                self.note_written_loc(crate::templ::written::WrittenKey::Type(t), floc);
                t
            });
            let destroyed = match q {
                PseudoDtorName::Ident(n) => {
                    let t = self.ast.types.dependent_name(TagKeyword::None, sq.nns, n);
                    self.note_written_loc(crate::templ::written::WrittenKey::Type(t), loc);
                    t
                }
                PseudoDtorName::Type(t, _) => t,
            };
            let e = self.builder().pseudo_destructor_q(obj.b, obj.arrow, true, destroyed, loc);
            if op_loc != loc {
                let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
            }
            let _ = self.ast.templates.pseudo_dtor_first.insert(e, (first, floc));
            // A member-rooted `S` is looked up there at instantiation.
            let _ = self.ast.templates.expr_begin.insert(e, sq.loc);
            return e;
        }
        let lookup_scope = |s: &Self, n| match scope {
            Some(c) => s.lookup_qualified(c, n, LookupKind::Ordinary),
            None => s.lookup_name(n, LookupKind::Ordinary),
        };
        // Diagnose ambiguous `~Q` before `F::` to match clang's diagnostic order.
        let mut dtor_ambig = false;
        let dtor_found = match q {
            PseudoDtorName::Ident(name) => {
                let found = lookup_scope(self, name);
                dtor_ambig = self.diagnose_dtor_type_ambiguity(&found, name, scope.is_none(), loc);
                Some(found)
            }
            PseudoDtorName::Type(..) => None,
        };
        let mut first_ambig = false;
        let first_found = if fty.is_none() {
            let found = lookup_scope(self, fname);
            first_ambig = self.diagnose_dtor_type_ambiguity(&found, fname, scope.is_none(), floc);
            Some(found)
        } else {
            None
        };
        if dtor_ambig || first_ambig {
            return self.recover_err(&[obj.base], loc);
        }
        let dependent = self.ast.types.is_dependent(obj.ty);
        let t1 = if let Some(t) = fty {
            Some((t, None))
        } else {
            let t1 = first_found.as_ref().and_then(|found| self.type_named_by(found));
            self.injected_named(t1).map(|(t, d)| (t, Some(d)))
        };
        // `Q` where the destructor name appears; then in the class `F`
        // names (`p->T::~T` where only `T`'s scope declares `T`).
        let mut dtor_shadow = None;
        let mut dtor_origin =
            if scope.is_some() { DtorLookupOrigin::InQual } else { DtorLookupOrigin::Lexical };
        let named: Option<(QualType, Option<DeclId>)> = match q {
            PseudoDtorName::Ident(name) => {
                let in_scope = dtor_found.as_ref().and_then(|found| {
                    let (ty, td) = self.type_named_by(found)?;
                    let shadow = self.found_using_shadow(found, td);
                    Some((ty, td, shadow, dtor_origin))
                });
                let found_q = in_scope.or_else(|| {
                    let d = t1.and_then(|(t, _)| self.ast.types.as_record(t))?;
                    let d = self.ast.definition(d)?;
                    let found = self.lookup_in_class(d, name, LookupKind::Ordinary);
                    let (ty, td) = self.type_named_by(&found)?;
                    let shadow = self.found_using_shadow(&found, td);
                    Some((ty, td, shadow, DtorLookupOrigin::InObjectClass))
                });
                found_q.map(|(t, d, s, o)| {
                    dtor_shadow = s;
                    dtor_origin = o;
                    let (t, d) = self.injected_named(Some((t, d))).unwrap_or((t, d));
                    (t, Some(d))
                })
            }
            PseudoDtorName::Type(t, qname) => {
                if self.records_written_refs() && self.inst.stack.is_empty() {
                    dtor_shadow = self
                        .written_type_entity(t, 0)
                        .and_then(|(d, _)| self.written_template_shadow(qname, scope, d));
                }
                Some((t, None))
            }
        };
        let name = match q {
            PseudoDtorName::Ident(n) => n,
            PseudoDtorName::Type(_, _) => fname,
        };
        // `p.F::~T()` with `p` a pointer to `T`: "use '->'" and the access
        // goes on as `p->F::~T()`, the scope type then checked against
        // `T` (clang `BuildPseudoDestructorExpr` checks the destroyed type
        // first; see `finish_member_destructor`).
        if let (Some((t, td)), Some((f, fd))) = (named, t1)
            && !arrow
            && !dependent
            && let Some(p) = self.ast.types.pointee(obj.ty)
            && !self.is_dependent_type(t)
            && self.same_unqual(p, t)
        {
            let msg = self
                .diag(DiagId::sema_member_reference_suggestion, op_loc)
                .arg(self.ty_arg(obj.ty))
                .arg("0");
            self.emit(msg);
            if !self.is_dependent_type(f) && !self.same_unqual(p, f) {
                let msg =
                    self.diag(DiagId::sema_pseudo_dtor_type_mismatch, floc).diff_args(self, p, f);
                self.emit(msg);
            }
            for d in [fd, td].into_iter().flatten() {
                self.mark_type_referenced(d);
            }
            let pb = conv::decay(self, obj.b);
            return self.builder().pseudo_destructor_q(pb, true, true, t, loc);
        }
        // `p->Inner::~Inner()` with `Inner` declared nowhere: the first
        // type-name is diagnosed at the definition even on a dependent
        // object (clang's `ActOnPseudoDestructorExpr`; WP-1192).
        if dependent && t1.is_none() {
            // `x.S::Only::~Only()`: `Only` can be in the object's class's
            // `S` (see `act_on_nested_name_component`; WP-5792).
            if let Some(sq) = qual
                && let Some(nns) = self.dtor_dependent_chain((base, arrow), sq.nns)
            {
                let ctx = self.decltype_scope_marker();
                let qual = Some(crate::using::Qualifier { ctx, nns, loc: sq.loc });
                let first = (fname, floc, fty);
                return self
                    .pseudo_destructor_named(base, qual, first, q, tilde, loc, op_loc, arrow);
            }
            let text = self.ast.symbols().as_str(fname).to_owned();
            let msg = self
                .diag(DiagId::sema_pseudo_dtor_not_type, floc)
                .arg(text)
                .arg(self.ty_arg(obj.ty));
            self.emit(msg);
            return self.recover_err(&[obj.base], loc);
        }
        let mut bad = false;
        for (n, at, ty) in [(name, loc, named), (fname, floc, t1)] {
            match ty {
                // `p->NS::S2::~Q()` / `p.T::~Q()` on a dependent object:
                // `Q` is looked up in `S` (4.2) or, after a
                // member-qualified `F`, as in `p.~Q()` (4.3), in the
                // object's class at instantiation ([basic.lookup.qual.general]/2).
                // `F` named a type here (diagnosed above otherwise).
                None if dependent => {
                    let first = t1.map(|(t, _)| (t, floc));
                    return self
                        .dependent_qualified_destructor_name(obj, qual, first, n, at, op_loc);
                }
                None => {
                    let text = self.ast.symbols().as_str(n).to_owned();
                    let msg = self
                        .diag(DiagId::sema_pseudo_dtor_not_type, at)
                        .arg(text)
                        .arg(self.ty_arg(obj.ty));
                    self.emit(msg);
                    bad = true;
                }
                Some((t, _)) if obj.def.is_none() && !dependent && !self.is_dependent_type(t) => {
                    if self.is_scalar(obj.ty) && !self.same_unqual(obj.ty, t) {
                        let msg = self
                            .diag(DiagId::sema_pseudo_dtor_type_mismatch, at)
                            .diff_args(self, obj.ty, t);
                        self.emit(msg);
                        bad = true;
                    }
                }
                Some(_) => {}
            }
        }
        let Some((destroyed, td)) = named.filter(|_| !bad) else {
            return self.recover_err(&[obj.base], loc);
        };
        for d in [t1.and_then(|t| t.1), td].into_iter().flatten() {
            self.mark_type_referenced(d);
        }
        let name_loc = if tilde.is_valid() { tilde } else { loc };
        let first = t1
            .map(|t| t.0)
            .filter(|&f| dependent && (qual.is_none() || !self.same_unqual(f, destroyed)));
        let r = self.finish_member_destructor(
            obj,
            destroyed,
            td,
            DtorQual::Implied,
            loc,
            name_loc,
            op_loc,
        );
        // Keep the first type-name even in `p->T::~T()` (WP-6864).
        // A distinct `F` in `p->S::F::~Q()` also needs a separate check
        // against the object at instantiation (WP-1173).
        if let Some(f) = first
            && self.ast.exprs.get(r).kind() == ExprKind::CXXPseudoDestructorExpr
        {
            let _ = self.ast.templates.pseudo_dtor_first.insert(r, (f, floc));
        }
        // `p->S::F::~Q()`: `S` is looked up in the object's class at
        // instantiation, as the qualifier of any member is
        // ([basic.lookup.qual.general]/2-3; WP-5792).
        if let (Some(sq), Some((f, _))) = (qual, t1)
            && self.ast.exprs.get(r).kind() == ExprKind::CXXPseudoDestructorExpr
        {
            let nns = self.ast.types.nns(kiln_ast::types::Nns::Type {
                prefix: Some(sq.nns),
                ty: self.unelaborated(f),
                template_kw: false,
            });
            self.note_dtor_qualifier(r, (base, arrow), nns, sq.loc);
            self.note_written_loc(crate::templ::written::WrittenKey::Nns(nns), floc);
            self.note_written_dtor_first_node(r, self.unelaborated(f), floc);
        }
        self.note_dtor_lookup(r, destroyed, dtor_shadow, dtor_origin);
        r
    }

    /// Whether `S` (`nns`) of `x.S::F::~Q` on object `base` can name
    /// something else in the object's class in an instantiation: the class
    /// is not known yet, or is open ([`Sema::object_class_qualifier_open`]).
    /// The current instantiation written as a specialization (`A<T *>` in a
    /// partial specialization, a member class template) is known.
    fn dtor_qualifier_open(&self, (base, arrow): (ExprId, bool), nns: kiln_ast::NnsId) -> bool {
        let bt = self.ety(base);
        if self.plain_object_class(bt, arrow).is_some() {
            return self.object_class_qualifier_open(bt, arrow, nns);
        }
        let t = &self.ast.types;
        let obj = if arrow { t.pointee(bt).or_else(|| t.element(bt)) } else { Some(bt) };
        self.is_dependent_member_object(base, arrow)
            && obj.is_none_or(|o| self.current_instantiation_record(o).is_none())
    }

    /// Keeps the qualifier `S::F::` (`nns`, at `at`) of pseudo-destructor
    /// `r` on object `base`, found where the expression is, if
    /// [`Sema::dtor_qualifier_open`].
    fn note_dtor_qualifier(
        &mut self,
        r: ExprId,
        object: (ExprId, bool),
        nns: kiln_ast::NnsId,
        at: Loc,
    ) {
        if self.ast.types.nns_prefix(nns).is_some() && self.dtor_qualifier_open(object, nns) {
            let _ = self.ast.templates.expr_nns.insert(r, nns);
            let _ = self.ast.templates.expr_begin.insert(r, at);
        }
    }

    /// `q` without an elaborated-type wrapper (`Q::TZ<int>`: `TZ<int>`).
    pub(crate) fn unelaborated(&self, q: QualType) -> QualType {
        match self.ast.types.view(q.ty()) {
            TypeView::Elaborated { named, .. } => named,
            _ => q,
        }
    }

    /// `x.N::~Q` on a class object (see [`Sema::act_on_member_destructor_q`]).
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    fn member_destructor_in(
        &mut self,
        base: ExprId,
        q: crate::using::Qualifier,
        name: kiln_source::symbol::Symbol,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        // `p->Self::template TI<int>::~Inner()` on a dependent object:
        // `~Inner` is the typename-specifier `Self::Inner` (4.2), checked
        // at instantiation as the destructor of a member of the first
        // type-name (clang's `getTypeName` with a dependent scope; the
        // injected-class-name `~TI` stays below; WP-1192).
        let dependent_prefix = self
            .dependent_destructor_prefix(base, arrow, q)
            .filter(|_| self.nns_last_name(q.nns) != Some(name));
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        if let Some((prefix, first)) = dependent_prefix {
            let destroyed = self.ast.types.dependent_name(TagKeyword::None, prefix, name);
            return self.dependent_prefix_pseudo_destructor(&obj, q, first, destroyed, loc, op_loc);
        }
        let named = match self.lookup_qualified_dtor_type(obj.def, q, name, loc) {
            Ok(Some((ty, td, shadow, origin))) => {
                let (ty, td) = self.injected_named(Some((ty, td))).unwrap_or((ty, td));
                Some((ty, td, shadow, origin))
            }
            Ok(None) => None,
            Err(()) => return self.recover_err(&[obj.base], loc),
        };
        let Some((destroyed, td, shadow, origin)) = named else {
            // `p->Base<T>::~Base()` with a dependent qualifier: `~Base`
            // names the class the qualifier denotes ([basic.lookup.qual]/
            // 4 — the injected-class-name of the same class template),
            // rebuilt as a qualified destructor member at instantiation.
            // An alias template has no injected-class-name: `p->A<T>::~A()`
            // goes on as `p->~A()` below (WP-1155).
            if self.is_dependent_ctx(q.ctx)
                && let kiln_ast::types::Nns::Type { prefix, ty, .. } =
                    self.ast.types.nns_view(q.nns)
                && self.nns_last_name(q.nns) == Some(name)
                && !self.is_alias_specialization(ty)
            {
                let e = self.builder().pseudo_destructor_q(obj.b, obj.arrow, true, ty, loc);
                if op_loc != loc {
                    let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
                }
                if prefix.is_none() {
                    let _ = self.ast.templates.pseudo_dtor_first.insert(e, (ty, q.loc));
                }
                return e;
            }
            // `p->C<T>::~D()` with no prefix: `C<T>` is the terminal
            // member-qualified name, so `~D` is looked up as in `p->~D()`
            // (4.3) — in the object's class at instantiation (WP-1155).
            if self.ast.types.is_dependent(obj.ty)
                && self.ast.types.nns_prefix(q.nns).is_none()
                && matches!(self.ast.types.nns_view(q.nns), kiln_ast::types::Nns::Type { .. })
            {
                return self.dependent_destructor_name(obj, name, loc, op_loc);
            }
            if !self.ast.types.is_dependent(obj.ty) && obj.def.is_none() {
                // `p->template A<T>::~A()` on an `int*`: no type-name.
                let text = self.ast.symbols().as_str(name).to_owned();
                let msg = self
                    .diag(DiagId::sema_pseudo_dtor_not_type, loc)
                    .arg(text)
                    .arg(self.ty_arg(obj.ty));
                self.emit(msg);
            } else if self.ast.types.is_dependent(obj.ty)
                || (self.is_dependent_ctx(q.ctx) && self.ast.types.nns_prefix(q.nns).is_some())
            {
                // `p->NS::X<T>::~Q()`, `p->C<T>::In::~Q()`: `Q` is looked
                // up in the prefix `S` (4.2) or, on a dependent object, as
                // a member-qualified name in its class (4.3; /2), at
                // instantiation. Without a prefix on a class object the
                // lookups `p->~Q()` makes are those above (4.3).
                return self.dependent_qualified_destructor_name(
                    obj,
                    Some(q),
                    None,
                    name,
                    loc,
                    op_loc,
                );
            } else {
                let text = self.ast.symbols().as_str(name).to_owned();
                let msg = self.diag(DiagId::sema_dtor_name_undeclared, loc).arg(text);
                self.emit(msg);
            }
            if let Some(def) = obj.def {
                return self.recover_member_lookup(obj.base, loc, def);
            }
            return self.recover_err(&[obj.base], loc);
        };
        let name_loc = if tilde.is_valid() { tilde } else { loc };
        let e = self.finish_member_destructor(
            obj,
            destroyed,
            Some(td),
            DtorQual::Written(q),
            loc,
            name_loc,
            op_loc,
        );
        if self.is_err_expr(e) {
            self.note_failed_member_lookup(e, q.ctx, shadow.or(Some(td)));
        }
        self.note_dtor_lookup(e, destroyed, shadow, origin);
        e
    }

    /// True if `ty` is written as a specialization of an alias template.
    fn is_alias_specialization(&self, ty: QualType) -> bool {
        matches!(self.ast.types.view(ty.ty()), TypeView::TemplateSpecialization { alias: true, .. })
    }

    /// Looks up the destructor type-name `name` after a qualifier `q`
    /// (`[basic.lookup.qual.general]/4.2`): in `q`'s prefix `S` first
    /// (preferring `q.ctx`'s injected-class-name when `S` finds `q.ctx`
    /// directly without a typedef or using-shadow so written-ref provenance
    /// keeps `InQual` + `how=injected`, WP-4668), then in `q.ctx`, then
    /// (when `q` has no dependent prefix) in the object's class, then in
    /// lexical scope (WP-4711).
    fn lookup_qualified_dtor_type(
        &mut self,
        obj_def: Option<DeclId>,
        q: crate::using::Qualifier,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) -> Result<Option<QualifiedDtorType>, ()> {
        let prefix_ctx = self.nns_prefix_ctx(q.nns);
        let prefix_res = if let Some(c) = prefix_ctx {
            let found = self.lookup_qualified(c, name, LookupKind::Ordinary);
            if self.diagnose_dtor_type_ambiguity(&found, name, false, loc) {
                return Err(());
            }
            self.type_named_by(&found).map(|(ty, td)| {
                let shadow = self.found_using_shadow(&found, td);
                (ty, td, shadow, DtorLookupOrigin::InPrefix)
            })
        } else {
            None
        };
        let qual_res = if self.is_dependent_ctx(q.ctx) {
            None
        } else {
            let found = self.lookup_qualified(q.ctx, name, LookupKind::Ordinary);
            if self.diagnose_dtor_type_ambiguity(&found, name, prefix_ctx.is_none(), loc) {
                return Err(());
            }
            self.type_named_by(&found).map(|(ty, td)| {
                let shadow = self.found_using_shadow(&found, td);
                (ty, td, shadow, DtorLookupOrigin::InQual)
            })
        };
        // A dependent prefix (`Base<T>::A::`, `U::A::`) must defer `~name`
        // to instantiation ([basic.lookup.qual.general]/4.2) rather than
        // falling back to the object's class or lexical scope here.
        let dep_prefix = self.ast.types.nns_prefix(q.nns).is_some() && prefix_ctx.is_none();
        let chosen = match (prefix_res, qual_res) {
            (Some((_, ptd, None, _)), Some(qr))
                if self.kind_of(ptd) == DeclKind::CXXRecord
                    && self.ast.first(ptd) == self.ast.first(q.ctx) =>
            {
                Some(qr)
            }
            (Some(pr), _) => Some(pr),
            (None, Some(qr)) => Some(qr),
            (None, None) => None,
        };
        if chosen.is_some() || dep_prefix {
            return Ok(chosen);
        }
        if let Some(def) = obj_def {
            let found = self.lookup_in_class(def, name, LookupKind::Ordinary);
            if self.diagnose_dtor_type_ambiguity(&found, name, false, loc) {
                return Err(());
            }
            if let Some((ty, td)) = self.type_named_by(&found) {
                let shadow = self.found_using_shadow(&found, td);
                return Ok(Some((ty, td, shadow, DtorLookupOrigin::InObjectClass)));
            }
        }
        let found = self.lookup_name(name, LookupKind::Ordinary);
        if self.diagnose_dtor_type_ambiguity(&found, name, true, loc) {
            return Err(());
        }
        Ok(self.type_named_by(&found).map(|(ty, td)| {
            let shadow = self.found_using_shadow(&found, td);
            (ty, td, shadow, DtorLookupOrigin::Lexical)
        }))
    }

    /// The context the prefix `S` of a nested-name-specifier `S::C::`
    /// names, when it is a namespace, a non-dependent class or enumeration,
    /// or the current instantiation ([temp.dep.type]/1,
    /// [basic.lookup.qual.general]/4.2; `None` without a prefix or for any
    /// other dependent prefix).
    fn nns_prefix_ctx(&self, nns: kiln_ast::ids::NnsId) -> Option<DeclId> {
        use kiln_ast::types::Nns;
        let p = self.ast.types.nns_prefix(nns)?;
        match self.ast.types.nns_view(p) {
            Nns::Global => Some(self.ast.tu),
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ns),
            Nns::Type { ty, .. } => {
                let r = if self.is_dependent_type(ty) {
                    self.nns_current_instantiation(ty)?
                } else {
                    let t = &self.ast.types;
                    t.as_record(ty).or_else(|| t.as_enum(ty))?
                };
                Some(self.ast.definition(r).unwrap_or(r))
            }
            _ => None,
        }
    }

    /// The class pattern `ty` names when `ty` is a dependent type naming
    /// the current instantiation ([temp.dep.type]/1): an injected-class-name
    /// (`E`), a current-instantiation specialization (`E<T>`, `E<T*>`), an
    /// enclosing nested or local class (`Outer<T>::Inner`), or an alias or
    /// typedef to one.
    pub(crate) fn nns_current_instantiation(&self, ty: QualType) -> Option<DeclId> {
        let mut q = ty;
        for _ in 0..16 {
            match self.ast.types.view(q.ty()) {
                TypeView::InjectedClassName { pattern, .. } => {
                    return (!self.is_unentered_dependent_class(pattern)).then_some(pattern);
                }
                TypeView::Record(r) => {
                    return (!self.is_unentered_dependent_class(r)).then_some(r);
                }
                TypeView::TemplateSpecialization { name, alias: false, .. } => {
                    let tmpl = self.ast.types.template_decl(name)?;
                    return self.current_instantiation(tmpl, q);
                }
                _ => {}
            }
            let n = self.ast.types.desugar_once(q);
            if n == q {
                return None;
            }
            q = n;
        }
        None
    }

    /// The template-name `name` of a destructor name `~name<args>` in a
    /// member access on `base` ([expr.prim.id.dtor]/1,
    /// [basic.lookup.qual.general]/4): looked up in the qualifier `N`
    /// (its injected-class-name, `p->N::C<int>::~C<int>()`), then in
    /// `N`'s prefix, then in the object's class (`c->~C<int>()` with `C`
    /// visible only there), then here.
    ///
    /// The object's class template specialization is instantiated first
    /// (`p->~C<long>()` on the only use of `N::C<long>`: its
    /// injected-class-name is a member, [temp.local]/1; WP-1155); an
    /// incomplete class is diagnosed by the access. `loc` is the name.
    pub fn classify_member_destructor_template(
        &mut self,
        base: ExprId,
        arrow: bool,
        qual: Option<crate::using::Qualifier>,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) -> crate::decl::NameClass {
        use crate::decl::NameClass;
        let mut scopes = Vec::with_capacity(3);
        if let Some(q) = qual {
            if !self.is_dependent_ctx(q.ctx) {
                scopes.push((q.ctx, DtorLookupOrigin::InQual));
            }
            if let Some(s) = self.nns_prefix_ctx(q.nns) {
                // `p->S::C<int>::~Q<int>()`: `Q` is looked up in `S` only
                // (4.2; the qualifier's own class first, as clang), not in
                // the object's class nor here (WP-1173).
                scopes.push((s, DtorLookupOrigin::InPrefix));
                return self.classify_destructor_template_in(q, &scopes, name, loc);
            }
        }
        if !self.is_err_expr(base) {
            let bt = self.ety(base);
            let obj = if arrow { self.ast.types.pointee(bt) } else { Some(bt) };
            if let Some(o) = obj
                && !self.is_dependent_type(o)
                && self.ast.types.as_record(o).is_some()
            {
                let _ = self.require_complete_silent(o, loc);
            }
            if let Some(r) = obj.and_then(|o| self.ast.types.as_record(o))
                && !self.is_dependent_type(self.tag_type(r))
            {
                scopes.push((self.ast.definition(r).unwrap_or(r), DtorLookupOrigin::InObjectClass));
            } else if let Some(t) = obj.and_then(|o| self.dependent_spec_template(o))
                && self.ast.decls.get(t).name().as_ident() == Some(name)
            {
                // `c->~C<X>()` on a `C<X>*` in a template: the
                // injected-class-name of the (dependent) specialization.
                self.note_dtor_template_lookup(loc, None, DtorLookupOrigin::InObjectClass);
                return NameClass::TypeTemplate(t);
            }
        }
        for (c, origin) in scopes {
            let found = self.classify_name(name, Some(c));
            if let NameClass::TypeTemplate(t) = found {
                let shadow = self
                    .records_written_refs()
                    .then(|| self.written_template_shadow(name, Some(c), t))
                    .flatten();
                self.note_dtor_template_lookup(loc, shadow, origin);
                return found;
            }
        }
        let found = self.classify_name(name, None);
        if let NameClass::TypeTemplate(t) = found {
            let shadow = self
                .records_written_refs()
                .then(|| self.written_template_shadow(name, None, t))
                .flatten();
            self.note_dtor_template_lookup(loc, shadow, DtorLookupOrigin::Lexical);
        }
        found
    }

    /// The template-name `name` of `~name<args>` after a qualifier `q`
    /// with a prefix `S` (`p->N::C<int>::~CA<int>()`), looked up in
    /// `scopes` (`q`'s class, then `S`; [basic.lookup.qual.general]/4.2).
    /// A class template found only where the expression is (`CA` at
    /// namespace scope) is clang's typo correction `no template named 'CA'
    /// in 'N::C<int>'; did you mean simply 'CA'?` at the qualifier, noting
    /// the template, and is used (WP-1173).
    fn classify_destructor_template_in(
        &mut self,
        q: crate::using::Qualifier,
        scopes: &[(DeclId, DtorLookupOrigin)],
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) -> crate::decl::NameClass {
        use crate::decl::NameClass;
        for &(c, origin) in scopes {
            let found = self.classify_name(name, Some(c));
            if let NameClass::TypeTemplate(t) = found {
                let shadow = self
                    .records_written_refs()
                    .then(|| self.written_template_shadow(name, Some(c), t))
                    .flatten();
                self.note_dtor_template_lookup(loc, shadow, origin);
                return found;
            }
        }
        // A non-template is diagnosed by the caller as before.
        let here = self.classify_name(name, None);
        let NameClass::TypeTemplate(t) = here else { return here };
        let shadow = self
            .records_written_refs()
            .then(|| self.written_template_shadow(name, None, t))
            .flatten();
        self.note_dtor_template_lookup(loc, shadow, DtorLookupOrigin::Lexical);
        let text = self.ast.symbols().as_str(name).to_owned();
        let note = self
            .diag(DiagId::note_entity_declared_here, self.typo_note_loc(t))
            .arg(format!("'{text}'"));
        // A dependent qualifier prints as written (`'N::C<X>'`).
        let desc = if self.is_dependent_ctx(q.ctx) {
            let n = self.nns_str(q.nns);
            format!("'{}'", n.strip_suffix("::").unwrap_or(&n))
        } else {
            self.qualifier_desc(q.ctx)
        };
        let msg = self
            .diag(DiagId::sema_no_member_template_suggest, q.loc)
            .arg(text.clone())
            .arg(desc)
            .arg(text)
            .with_note(note);
        self.emit(msg);
        here
    }

    /// The class template of a dependent specialization type `C<X>`.
    fn dependent_spec_template(&self, o: QualType) -> Option<DeclId> {
        use kiln_ast::types::TemplateName;
        if !self.is_dependent_type(o) {
            return None;
        }
        let c = self.ast.types.canonical(o);
        let TypeView::TemplateSpecialization { name, .. } = self.ast.types.view(c.ty()) else {
            return None;
        };
        let mut n = name;
        for _ in 0..64 {
            match self.ast.types.template_name_view(n) {
                TemplateName::Qualified { underlying, .. } => n = underlying,
                TemplateName::Template(d) => {
                    return (self.kind_of(d) == DeclKind::ClassTemplate).then_some(d);
                }
                _ => return None,
            }
        }
        None
    }

    /// `~name<args>` in a member access where `name` (classified as
    /// `class` by [`Sema::classify_member_destructor_template`]) names no
    /// class template: after a qualifier "destructor name 'name' does
    /// not refer to a template"; unqualified, a non-template is "'name'
    /// does not refer to a template" and an undeclared name is no member
    /// of the object's class (clang's `ActOnMemberAccessExpr` /
    /// `getDestructorName`).
    pub fn diagnose_destructor_non_template(
        &mut self,
        base: ExprId,
        arrow: bool,
        qualified: bool,
        class: crate::decl::NameClass,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) {
        use crate::decl::NameClass;
        let text = self.ast.symbols().as_str(name).to_owned();
        if qualified {
            let msg = self.diag(DiagId::sema_dtor_name_not_template, loc).arg(text);
            self.emit(msg);
            return;
        }
        let found = match class {
            NameClass::Type(_, d) | NameClass::Value(d) | NameClass::Namespace(d) => Some(d),
            _ => None,
        };
        if let Some(d) = found {
            let at = self.ast.decls.get(d).loc();
            let msg = self
                .diag(DiagId::sema_does_not_refer_to_template, loc)
                .arg(text)
                .with_note(self.diag(DiagId::note_declared_non_template, at));
            self.emit(msg);
            return;
        }
        let bt = if self.is_err_expr(base) { QualType::ERROR } else { self.ety(base) };
        let obj = if arrow { self.pointee_sugared(bt) } else { Some(bt) };
        if let Some(o) = obj.filter(|o| self.ast.types.as_record(*o).is_some()) {
            let t = self.ast.types.unqualified(o);
            let msg = self.diag(DiagId::sema_no_member, loc).arg(text).arg(self.ty_arg(t));
            self.emit(msg);
            return;
        }
        // `p->~Nope<int>()` on a scalar: clang's "use of undeclared".
        let id = if matches!(class, NameClass::Undeclared | NameClass::UndeclaredTemplate) {
            DiagId::sema_undeclared_use
        } else {
            DiagId::sema_no_template_named
        };
        let msg = self.diag(id, loc).arg(text);
        self.emit(msg);
    }

    /// `x.N::~C<args>()` / `p->~C<args>()` on a class object: the
    /// destructor of the class type `destroyed` the template-id names
    /// ([expr.prim.id.dtor]/1), a member of the qualifier `N` when one is
    /// written ([expr.ref]/4: the call is then not virtual,
    /// [class.virtual]/16). `tilde` is the `~`, `loc` the template name.
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub fn act_on_member_destructor_type_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        destroyed: QualType,
        tilde: Loc,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let tpl_lookup = self.written_walk_prov.dtor_template_lookup.remove(&loc);
        let (shadow, origin) = tpl_lookup.unwrap_or((
            None,
            if qual.is_some() { DtorLookupOrigin::InQual } else { DtorLookupOrigin::Lexical },
        ));
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let name_loc = if tilde.is_valid() { tilde } else { loc };
        // `c->~C<long>()` on a `C<int>`: the member `~C<long>` is looked
        // up in the object's class, so a mismatch is "no member named
        // '~C'" (clang builds the member reference by that name).
        if qual.is_none()
            && let Some(def) = obj.def
            && !self.ast.types.is_dependent(obj.ty)
            && !self.ast.types.is_dependent(destroyed)
            && !self.is_error_type(destroyed)
        {
            if let Some(c) =
                self.ast.types.as_record(destroyed).and_then(|r| self.ast.definition(r))
            {
                self.ensure_implicit(c, crate::class::special::SpecialKind::Dtor);
            }
            let canon = self.ast.types.canonical(destroyed).ty();
            let dn = self.ast.names.destructor(canon);
            let DtorObject { base, b, ty, arrow, .. } = obj;
            let e = self.member_access(base, b, ty, def, arrow, dn, None, name_loc);
            let e = self.note_dtor_written_type(e, destroyed);
            self.note_dtor_lookup(e, destroyed, shadow, origin);
            return e;
        }
        let q = qual.map_or(DtorQual::None, DtorQual::Written);
        let e = self.finish_member_destructor(obj, destroyed, None, q, loc, name_loc, op_loc);
        self.note_dtor_lookup(e, destroyed, shadow, origin);
        e
    }

    fn note_dtor_written_type(&mut self, e: ExprId, destroyed: QualType) -> ExprId {
        if self.ast.exprs.get(e).kind() == ExprKind::MemberExpr
            && (self.ast.types.has_written_exprs(destroyed) || self.records_written_refs())
        {
            self.builder().set_dtor_written_type(e, destroyed);
        }
        e
    }

    pub(crate) fn found_using_shadow(
        &self,
        found: &crate::lookup::Found,
        entity: DeclId,
    ) -> Option<DeclId> {
        let key = self.ast.first(self.ast.strip_shadow(entity));
        found.found.first().copied().filter(|&s| {
            self.kind_of(s) == DeclKind::UsingShadow
                && self.ast.first(self.ast.strip_shadow(s)) == key
        })
    }

    fn note_dtor_lookup(
        &mut self,
        e: ExprId,
        destroyed: QualType,
        shadow: Option<DeclId>,
        origin: DtorLookupOrigin,
    ) {
        if self.records_written_refs() && self.inst.stack.is_empty() && !self.is_err_expr(e) {
            self.written_walk_prov
                .dtor_lookup
                .insert(e, DtorTypeLookup { destroyed, shadow, origin });
        }
    }

    fn note_dtor_template_lookup(
        &mut self,
        loc: Loc,
        shadow: Option<DeclId>,
        origin: DtorLookupOrigin,
    ) {
        if self.records_written_refs() && self.inst.stack.is_empty() && loc.is_valid() {
            self.written_walk_prov.dtor_template_lookup.insert(loc, (shadow, origin));
        }
    }

    /// True if `a` and `b` are the same type ignoring top-level cv.
    fn same_unqual(&self, a: QualType, b: QualType) -> bool {
        let x = self.ast.types.canonical(a);
        let y = self.ast.types.canonical(b);
        QualType::unqual(x.ty()) == QualType::unqual(y.ty())
    }

    /// A single qualifier that names the destroyed type, for example
    /// `T::~T`. A dependent prefix (recorded in `expr_begin`) still requires
    /// its own lookup even when the types agree (WP-1155, WP-6864).
    pub(crate) fn repeated_dtor_qualifier(&self, e: ExprId) -> Option<Loc> {
        let &(first, at) = self.ast.templates.pseudo_dtor_first.get(e)?;
        let (_, _, destroyed) = self.ast.exprs.pseudo_destructor(e);
        (!self.ast.templates.expr_begin.contains(e) && self.same_unqual(first, destroyed))
            .then_some(at)
    }

    /// A pseudo-destructor `base.~T` / `base->~T` formed again at
    /// instantiation with the substituted object and destroyed type: a
    /// class type now names its destructor (clang's
    /// `TreeTransform::RebuildCXXPseudoDestructorExpr`).
    /// `qualified`: the name was qualified (`p->T::~T`), so a class type
    /// names its destructor as a qualified member ([expr.ref]/4).
    pub fn rebuild_member_destructor(
        &mut self,
        base: ExprId,
        destroyed: QualType,
        qualified: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let qual = if qualified { DtorQual::Implied } else { DtorQual::None };
        match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(obj) => self.finish_member_destructor(obj, destroyed, None, qual, loc, loc, op_loc),
            Err(e) => e,
        }
    }

    /// The instantiation of `p->S::F::~Q()` with a dependent `S`
    /// ([`kiln_ast::templates::TemplateTables::pseudo_dtor_first`]): as
    /// [`Sema::rebuild_member_destructor`], and on a scalar object the
    /// substituted `F` (`first`, at `floc`) must also name the object's
    /// type ([expr.prim.id.dtor]/2; WP-1155).
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    pub(crate) fn rebuild_pseudo_destructor_first(
        &mut self,
        base: ExprId,
        (first, floc): (QualType, Loc),
        destroyed: QualType,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let obj = match self.destructor_object(base, loc, op_loc, arrow) {
            Ok(o) => o,
            Err(e) => return e,
        };
        self.pseudo_destructor_first_in(obj, (first, floc), destroyed, loc, op_loc)
    }

    /// [`Sema::rebuild_pseudo_destructor_first`] on the converted object.
    fn pseudo_destructor_first_in(
        &mut self,
        obj: DtorObject,
        (first, floc): (QualType, Loc),
        destroyed: QualType,
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        // A specialization named only here (`p->Self::template
        // TJ<int>::~TJ<int>()`) is instantiated for the member lookup in
        // it (WP-1192).
        for t in [first, destroyed] {
            if obj.def.is_some()
                && !self.is_dependent_type(t)
                && self.ast.types.as_record(t).is_some()
            {
                let _ = self.require_complete_silent(t, loc);
            }
        }
        // A first type-name that is no class is "not a class" on a class
        // object even when it is the destroyed type (`p->Self::I::~I()`,
        // clang's `RebuildCXXPseudoDestructorExpr`; WP-1192).
        if obj.def.is_some()
            && !self.is_dependent_type(first)
            && !self.is_error_type(first)
            && (!self.same_unqual(first, destroyed) || self.ast.types.as_record(first).is_none())
        {
            return self.rebuild_class_destructor_first(obj, (first, floc), destroyed, loc, op_loc);
        }
        let ty = obj.ty;
        let bad = obj.def.is_none()
            && !self.ast.types.is_dependent(ty)
            && !self.is_dependent_type(first)
            && self.is_scalar(ty)
            && !self.same_unqual(ty, first);
        // clang checks the destroyed type first.
        let r = self.finish_member_destructor(
            obj,
            destroyed,
            None,
            DtorQual::Implied,
            loc,
            loc,
            op_loc,
        );
        if !bad {
            return r;
        }
        let msg =
            self.diag(DiagId::sema_pseudo_dtor_type_mismatch, floc).diff_args(self, ty, first);
        self.emit(msg);
        if self.is_err_expr(r) { r } else { self.recover_err(&[r], loc) }
    }

    /// [`Sema::rebuild_pseudo_destructor_first`] on a class object whose
    /// first type-name `F` (`first`) is not the destroyed type `Q`: the
    /// name is the qualified member `F::~Q` ([expr.ref]/4,
    /// [basic.lookup.qual.general]/4.6), so `F` must be a class (else
    /// "'F' is not a class, namespace, or enumeration"), `~Q` must name
    /// `F`'s destructor ("no member named '~Q' in 'F'"), and `F` must be
    /// the object's class or a base (`'F::~F' is not a member of class
    /// 'X'`), as for the non-dependent `p->S::F::~Q()` (WP-1173).
    fn rebuild_class_destructor_first(
        &mut self,
        obj: DtorObject,
        (first, floc): (QualType, Loc),
        destroyed: QualType,
        loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let fc = self.ast.types.as_record(first).map(|r| self.ast.definition(r).unwrap_or(r));
        let Some(fc) = fc else {
            let msg =
                self.diag(DiagId::sema_expected_class_or_namespace, floc).arg(self.ty_arg(first));
            self.emit(msg);
            return self.recover_err(&[obj.base], loc);
        };
        let nns = self.ast.types.nns(kiln_ast::types::Nns::Type {
            prefix: None,
            ty: first,
            template_kw: false,
        });
        let q = crate::using::Qualifier { ctx: fc, nns, loc: floc };
        self.finish_member_destructor(obj, destroyed, None, DtorQual::Written(q), loc, loc, op_loc)
    }

    /// The object of a destructor member access: `->` through
    /// `operator->` ([over.ref]/1), the pointee for `->`, and a complete
    /// class. `Err` with the recovery expression after diagnosing.
    fn destructor_object(
        &mut self,
        base: ExprId,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> Result<DtorObject, ExprId> {
        if self.is_err_expr(base) {
            return Err(self.recover_err(&[base], loc));
        }
        self.note_applied_arrow(base, arrow);
        let bt = self.ety(base);
        let dependent = self.ast.types.is_dependent(bt);
        let (base, arrow) = if arrow && !dependent && self.ast.types.as_record(bt).is_some() {
            match self.arrow_base(base, op_loc) {
                crate::overload::arrow::ArrowBase::Arrow(e) => {
                    self.note_applied_arrow_chain(e);
                    (e, true)
                }
                crate::overload::arrow::ArrowBase::Dot => (base, false),
                crate::overload::arrow::ArrowBase::Err => {
                    return Err(self.recover_err(&[base], loc));
                }
            }
        } else {
            (base, arrow)
        };
        let bt = self.ety(base);
        let (b, ty) = if arrow {
            if self.ast.types.is_pointer(bt) {
                let p = self.pointee_sugared(bt).unwrap_or(QualType::ERROR);
                (conv::decay_dependent(self, base), p)
            } else if dependent {
                (base, QualType::DEPENDENT)
            } else {
                let msg = self
                    .diag(DiagId::sema_member_reference_suggestion, op_loc)
                    .arg(self.ty_arg(bt))
                    .arg("1");
                self.emit(msg);
                return Err(self.recover_err(&[base], loc));
            }
        } else if !dependent && (self.ast.types.is_array(bt) || self.ast.types.is_function(bt)) {
            let d = conv::decay(self, base);
            (d, self.ety(d))
        } else {
            (base, bt)
        };
        let rec = if self.ast.types.is_dependent(ty) { None } else { self.ast.types.as_record(ty) };
        let mut def = None;
        if let Some(r) = rec {
            let complete = self.this_outside_member_body(r) || self.require_complete(ty, op_loc);
            let Some(d) = self.ast.definition(r).filter(|_| complete) else {
                let msg = self
                    .diag(DiagId::sema_member_reference_incomplete, op_loc)
                    .arg(self.ty_arg(ty));
                self.emit(self.incomplete_note(msg, ty));
                return Err(self.recover_member_lookup(base, loc, r));
            };
            def = Some(d);
        }
        Ok(DtorObject { base, b, ty, def, arrow })
    }

    /// The destructor member access `finish_member_destructor` leaves for
    /// instantiation: a dependent object or destroyed type, or a class
    /// object whose dependent written qualifier is checked then.
    fn deferred_member_destructor(
        &mut self,
        (b, arrow, has_def, obj_ty, destroyed): (ExprId, bool, bool, QualType, QualType),
        qual: DtorQual,
        loc: Loc,
        name_loc: Loc,
        op_loc: Loc,
    ) -> Option<ExprId> {
        // `p->T::~Q()` on a class object, `Q` found there: the dependent
        // qualifier `T` must name that class (or a base, [expr.ref]/4),
        // checked as a first type-name at instantiation
        // (`rebuild_pseudo_destructor_first`; WP-1737).
        if let DtorQual::Written(q) = qual
            && has_def
            && !self.ast.types.is_dependent(destroyed)
            && self.is_dependent_ctx(q.ctx)
            && let Some(first) = match self.ast.types.nns_view(q.nns) {
                kiln_ast::types::Nns::Type { ty, .. } => Some(ty),
                kiln_ast::types::Nns::Identifier { prefix: Some(p), name } => {
                    Some(self.ast.types.dependent_name(TagKeyword::None, p, name))
                }
                _ => None,
            }
        {
            // Diagnosed at the `~` as the destructor member is.
            let e = self.builder().pseudo_destructor_q(b, arrow, true, destroyed, name_loc);
            if op_loc != name_loc {
                let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
            }
            let _ = self.ast.templates.pseudo_dtor_first.insert(e, (first, q.loc));
            let _ = self.ast.templates.expr_begin.insert(e, q.loc);
            return Some(e);
        }
        if self.ast.types.is_dependent(obj_ty) || self.ast.types.is_dependent(destroyed) {
            let qualified = !matches!(qual, DtorQual::None);
            let e = self.builder().pseudo_destructor_q(b, arrow, qualified, destroyed, loc);
            // The `.`/`->`, where an instantiation diagnoses the access.
            if op_loc != loc {
                let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
            }
            // `this->X<T>::~X()`: the qualifier is the written template-id,
            // while the destroyed type can be an injected-class-name.
            if let DtorQual::Written(q) = qual
                && let kiln_ast::types::Nns::Type { prefix: None, ty, .. } =
                    self.ast.types.nns_view(q.nns)
                && self.same_unqual(ty, destroyed)
            {
                let _ = self.ast.templates.pseudo_dtor_first.insert(e, (ty, q.loc));
            }
            // `p->S::TT<int>::~TT<int>()` (`F` not an identifier).
            if let DtorQual::Written(q) = qual
                && !self.is_dependent_ctx(q.ctx)
            {
                self.note_dtor_qualifier(e, (b, arrow), q.nns, q.loc);
            }
            return Some(e);
        }
        None
    }

    /// Whether `p->~T()` is a pseudo-destructor call for the type `t`. A
    /// vector type is destroyed like a scalar (clang
    /// `BuildPseudoDestructorExpr` accepts `isVectorType`; libstdc++'s
    /// `is_destructible` probes `declval<T&>().~T()`). An enumeration in its
    /// own list is incomplete, so not of a scalar type yet.
    fn has_pseudo_destructor(&self, t: QualType) -> bool {
        (self.is_scalar(t) || self.is_vector_type(t)) && !self.is_open_enum_instance(t)
    }

    /// The destructor member access of `obj` naming `destroyed` (found as
    /// `td` by destructor name lookup, `None` when substituted). `name_loc`
    /// is where the destructor name begins (the `~`; the destroyed type
    /// when substituted, as clang's `RebuildCXXPseudoDestructorExpr`).
    #[allow(clippy::too_many_arguments, reason = "the parts of a member access")]
    fn finish_member_destructor(
        &mut self,
        obj: DtorObject,
        destroyed: QualType,
        td: Option<DeclId>,
        qual: DtorQual,
        loc: Loc,
        name_loc: Loc,
        op_loc: Loc,
    ) -> ExprId {
        let DtorObject { base, b, ty: obj_ty, def, arrow } = obj;
        if self.is_error_type(destroyed) {
            return self.recover_err(&[base], loc);
        }
        // Inside a class template, its injected-class-name names the
        // dependent `X<P...>` ([temp.local]/1), substituted with the class:
        // `this->~X()` in libstdc++ `_Sp_counted_ptr_inplace::_M_destroy`.
        let destroyed = match td {
            Some(td) if destroyed == self.tag_type(td) => {
                self.injected_tag_type(td).unwrap_or(destroyed)
            }
            _ => destroyed,
        };
        let parts = (b, arrow, def.is_some(), obj_ty, destroyed);
        if let Some(e) = self.deferred_member_destructor(parts, qual, loc, name_loc, op_loc) {
            return e;
        }
        let same = self.same_unqual(obj_ty, destroyed);
        if let Some(def) = def
            && !matches!(qual, DtorQual::None)
        {
            // `x.N::~Q`: the destructor of the class `Q` names, a member of
            // `N` (the class itself when the qualifier was substituted);
            // `member_access` checks that `N` is the object's class or a
            // base ([expr.ref]/4) and records the qualifier, so the call
            // is not virtual ([class.virtual]/16).
            let class = self.ast.types.as_record(destroyed).and_then(|r| self.ast.definition(r));
            let q = if let DtorQual::Written(q) = qual {
                q
            } else {
                let Some(c) = class else {
                    let msg = self
                        .diag(DiagId::sema_dtor_type_mismatch, loc)
                        .arg(self.ty_arg(destroyed))
                        .arg(self.ty_arg(obj_ty));
                    self.emit(msg);
                    return self.recover_err(&[base], loc);
                };
                let ty = self.class_type(c);
                let nns = self.ast.types.nns(kiln_ast::types::Nns::Type {
                    prefix: None,
                    ty,
                    template_kw: false,
                });
                crate::using::Qualifier { ctx: c, nns, loc: name_loc }
            };
            let canon = self.ast.types.canonical(destroyed).ty();
            if let Some(c) = class {
                self.ensure_implicit(c, crate::class::special::SpecialKind::Dtor);
            }
            let dn = self.ast.names.destructor(canon);
            // The type-name as written names the destructor a deleted
            // use is about (spec/diag.md §10.6).
            let saved = self.written_dtor_name.replace((name_loc, loc));
            let e = self.member_access(base, b, obj_ty, def, arrow, dn, Some(q), name_loc);
            self.written_dtor_name = saved;
            return self.note_dtor_written_type(e, destroyed);
        }
        if let Some(def) = def {
            if !same {
                let mut msg = self
                    .diag(DiagId::sema_dtor_type_mismatch, loc)
                    .arg(self.ty_arg(destroyed))
                    .arg(self.ty_arg(obj_ty));
                if let Some(td) = td {
                    let note = self
                        .diag(DiagId::note_dtor_type_found, self.ast.decls.get(td).loc())
                        .arg(self.ty_arg(destroyed));
                    msg = msg.with_note(note);
                }
                self.emit(msg);
                return self.recover_err(&[base], loc);
            }
            self.ensure_implicit(def, crate::class::special::SpecialKind::Dtor);
            let canon = self.ast.types.canonical(self.class_type(def)).ty();
            let dn = self.ast.names.destructor(canon);
            let saved = self.written_dtor_name.replace((name_loc, loc));
            let e = self.member_access(base, b, obj_ty, def, arrow, dn, None, name_loc);
            self.written_dtor_name = saved;
            return self.note_dtor_written_type(e, destroyed);
        }
        if !self.has_pseudo_destructor(obj_ty) {
            let msg = self
                .diag(DiagId::sema_pseudo_dtor_base_not_scalar, op_loc)
                .arg(self.ty_arg(obj_ty));
            self.emit(msg);
            return self.recover_err(&[base], loc);
        }
        if !same {
            // `p.~T()` with `p` a pointer to `T`: a pseudo-destructor of
            // the pointer only when the name denotes the pointer type
            // ([expr.prim.id.dtor]/2, [expr.ref]/2); naming the pointee
            // suggests `->` (clang `BuildPseudoDestructorExpr`), and the
            // access goes on as `p->~T()`: the call is a `void`
            // expression whatever the pointee (a class too, as clang
            // recovers it).
            if !arrow
                && self.ast.types.is_pointer(obj_ty)
                && self.ast.types.pointee(obj_ty).is_some_and(|p| self.same_unqual(p, destroyed))
            {
                let msg = self
                    .diag(DiagId::sema_member_reference_suggestion, op_loc)
                    .arg(self.ty_arg(obj_ty))
                    .arg("0");
                self.emit(msg);
                let qualified = !matches!(qual, DtorQual::None);
                let p = conv::decay(self, b);
                return self.builder().pseudo_destructor_q(p, true, qualified, destroyed, loc);
            }
            let msg = self
                .diag(DiagId::sema_pseudo_dtor_type_mismatch, loc)
                .diff_args(self, obj_ty, destroyed);
            self.emit(msg);
            return self.recover_err(&[base], loc);
        }
        let qualified = !matches!(qual, DtorQual::None);
        self.builder().pseudo_destructor_q(b, arrow, qualified, destroyed, loc)
    }

    /// A destructor's type-name found as the injected-class-name of a
    /// class template's pattern or partial specialization, inside it,
    /// names the injected-class-name type `X<P...>` ([temp.local]/1),
    /// which instantiation substitutes, not the pattern's own record
    /// (`this->~X()` in a member of `X<T>`, [expr.prim.id.dtor]/2).
    pub(crate) fn injected_named(
        &mut self,
        n: Option<(QualType, DeclId)>,
    ) -> Option<(QualType, DeclId)> {
        let (ty, d) = n?;
        let d0 = self.ast.strip_shadow(d);
        Some((self.injected_tag_type(d0).unwrap_or(ty), d))
    }

    /// Diagnoses an ambiguous type lookup for a destructor or pseudo-destructor
    /// name ([expr.prim.id.dtor], [namespace.udecl], [class.member.lookup]).
    /// `UnresolvedUsingValue` declarations are ignored so a lone
    /// `using typename` beside a value `using` remains valid.
    fn diagnose_dtor_type_ambiguity(
        &mut self,
        found: &crate::lookup::Found,
        name: kiln_source::symbol::Symbol,
        unqualified: bool,
        loc: Loc,
    ) -> bool {
        if self.diagnose_member_ambiguity(found, kiln_ast::names::DeclName::ident(name), loc) {
            return true;
        }
        let non_val: Vec<DeclId> = found
            .decls
            .iter()
            .copied()
            .filter(|&d| self.kind_of(self.ast.strip_shadow(d)) != DeclKind::UnresolvedUsingValue)
            .collect();
        if non_val.len() > 1 && self.ast.is_ambiguous_ordinary_lookup(&non_val) {
            self.diagnose_ambiguous_reference(
                kiln_ast::names::DeclName::ident(name),
                &non_val,
                unqualified,
                loc,
            );
            return true;
        }
        false
    }

    /// The type and type declaration a lookup result names, if it names a
    /// type (the type-name of a destructor name).
    pub(crate) fn type_named_by(&self, found: &crate::lookup::Found) -> Option<(QualType, DeclId)> {
        let d = found
            .decls
            .iter()
            .map(|&d| self.ast.strip_shadow(d))
            .find(|&d| self.kind_of(d) != DeclKind::UnresolvedUsingValue)?;
        let k = self.kind_of(d);
        if !crate::lookup::is_type_kind(k) {
            return None;
        }
        let ty = if matches!(
            k,
            DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::TemplateTypeParm
                | DeclKind::UnresolvedUsingTypename
        ) {
            self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR)
        } else {
            self.tag_type(d)
        };
        Some((ty, d))
    }

    #[allow(clippy::too_many_arguments, reason = "the operands of a field member access")]
    fn field_member_of_object(
        &mut self,
        b: ExprId,
        obj_class: DeclId,
        quals: Quals,
        arrow: bool,
        m: DeclId,
        kind: DeclKind,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
        extra: Option<DeclRefExtra>,
        loc: Loc,
    ) -> ExprId {
        // Capture before `object_to_class_as` wraps a dependent `this` /
        // object in `UncheckedDerivedToBase` to a non-dependent base class
        // (which clears `ExprDeps::TYPE` on the cast; when the object's class
        // has a dependent base, an inherited field from a non-dependent base
        // is type-dependent as in clang 19 and clang 22, WP-4785).
        let base_type_dep = self.expr_is_type_dependent(b);
        let orig_class = obj_class;
        let Some(target) = self.declaring_class(m) else {
            unreachable!(
                "a non-static data member reaching a member access is a member of a \
                 class: found by lookup in `obj_class`, a splice whose \
                 `declaring_class` names a base, or a structured binding's field"
            )
        };
        let (b, obj_class) = self.object_to_qualifier(b, arrow, obj_class, quals, nns, target);
        if self.is_err_expr(b) {
            return b;
        }
        let written = self.member_qualifier_type(nns, target);
        let b = self.object_to_class_as(
            b,
            arrow,
            obj_class,
            quals,
            (target, written),
            quals,
            CastKind::UncheckedDerivedToBase,
        );
        if self.is_err_expr(b) {
            return b;
        }
        let res = if kind == DeclKind::Field {
            // The qualifier as written and any using-shadow stay on the
            // access (clang's `MemberExpr`): instantiation looks `B::m` up in
            // `B` only, never in the derived class ([class.qual]/1), and
            // written refs read `found_decl` (WP-3731).
            self.field_access_extra(b, m, quals, arrow, loc, extra)
        } else {
            let chain: Vec<DeclId> =
                self.ast.lists.iter::<DeclId>(self.ast.indirect_field_chain(m)).collect();
            self.ast.decls.set_flags(m, DeclFlags::REFERENCED);
            let mut cur = b;
            let mut arrow_now = arrow;
            let mut q = quals;
            let indirect_shadow = shadow.map(|s| DeclRefExtra {
                qualifier: None,
                template_args: None,
                found_decl: Some(s),
            });
            let last = chain.len().saturating_sub(1);
            for (i, f) in chain.into_iter().enumerate() {
                let x = if i == last { indirect_shadow } else { None };
                cur = self.field_access_extra(cur, f, q, arrow_now, loc, x);
                q = self.ast.types.effective_quals(self.ety(cur));
                arrow_now = false;
            }
            cur
        };
        if base_type_dep
            && self.has_dependent_bases(orig_class)
            && !self.ast.decls.get(m).has(DeclFlags::DEPENDENT_CTX)
            && !self.is_err_expr(res)
        {
            self.ast.exprs.mark_type_dependent(res);
        }
        res
    }

    /// Member `m` of the object `b` (a pointer for `arrow`) of class type
    /// `obj_ty` (complete class `obj_class`), named with qualifier `nns`
    /// if any (recorded: a qualified call is not virtual,
    /// [class.virtual]/16).
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn member_of_object(
        &mut self,
        b: ExprId,
        obj_ty: QualType,
        obj_class: DeclId,
        arrow: bool,
        m: DeclId,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        let quals = self.ast.types.effective_quals(obj_ty);
        let extra = (shadow.is_some() || nns.is_some()).then_some(DeclRefExtra {
            qualifier: nns,
            template_args: None,
            found_decl: shadow,
        });
        let kind = self.kind_of(m);
        if kind.is_function() && self.ast.decls.get(m).has(DeclFlags::INVALID) {
            // An already-invalid member function: erroneous, undiagnosed
            // (as a reference to it by name, expr.rs).
            return self.recover_err(&[b], loc);
        }
        match kind {
            DeclKind::Field | DeclKind::IndirectField => self.field_member_of_object(
                b, obj_class, quals, arrow, m, kind, shadow, nns, extra, loc,
            ),
            DeclKind::Var | DeclKind::EnumConstant | DeclKind::CXXMethod
                if kind != DeclKind::CXXMethod || self.is_static_method(m) =>
            {
                self.ast.decls.set_flags(m, DeclFlags::REFERENCED);
                let declared = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                let ref_init_missing =
                    kind == DeclKind::Var && self.odr_ref_initializer_missing(m, declared);
                if kind == DeclKind::Var {
                    self.note_var_referenced(m, loc);
                }
                if kind == DeclKind::CXXMethod {
                    if self.diagnose_unsatisfied_use(m, loc) {
                        return self.recover_err(&[b], loc);
                    }
                    self.diagnose_deleted_use(m, loc);
                    // `x.f` of a static member function takes its type:
                    // a placeholder return type is deduced first, as for
                    // `C::f` ([dcl.spec.auto.general]/12, clang
                    // `DeduceReturnType` in `BuildMemberExpr`).
                    if self.check_undeduced_use(m, loc) {
                        return self.recover_err(&[b], loc);
                    }
                }
                let ty = self.non_reference(self.ast.decls.get(m).ty().unwrap_or(declared));
                let e = self.build_member_expr(b, m, ty, arrow, loc, extra);
                if !self.in_unevaluated() && kind == DeclKind::CXXMethod {
                    if let Some(ule) = self.deferring_template_id_use {
                        if self.in_template() {
                            self.exc_spec_needed(m, loc);
                        } else {
                            self.defer_template_id_use(ule, e, m, loc, false);
                        }
                    } else {
                        self.mark_function_named(m, loc);
                    }
                } else if kind == DeclKind::CXXMethod {
                    self.exc_spec_needed(m, loc);
                    // A template-id waits for its use point, as above
                    // (`commit_template_id_use`). `x.f<int>` as an operand
                    // that is no call is an error, so no valid program
                    // tells the two points apart.
                    if self.in_unevaluated_constant() && self.deferring_template_id_use.is_none() {
                        self.mark_function_named(m, loc);
                    }
                } else if !self.in_unevaluated() && kind == DeclKind::Var {
                    self.mark_var_named(e, m, loc, ref_init_missing);
                }
                e
            }
            k if k.is_function() && k != DeclKind::Function => {
                self.ast.decls.set_flags(m, DeclFlags::REFERENCED);
                // A member whose constraints are not satisfied names
                // nothing ([expr.prim.id.general]/4; clang's failed
                // `DiagnoseUseOfDecl` yields `ExprError`): the call never
                // deduces its placeholder return type, so the definition
                // is not instantiated ([temp.inst]/5), and in a
                // requires-expression the requirement is just unsatisfied.
                if self.diagnose_unsatisfied_use(m, loc) {
                    return self.recover_err(&[b], loc);
                }
                self.diagnose_deleted_use(m, loc);
                self.build_member_expr(b, m, QualType::BOUND_MEMBER, arrow, loc, extra)
            }
            // Any other member (a member class template or alias
            // template; [expr.ref]/7 gives `E1.E2` a meaning only for the
            // kinds above): clang's catch-all in `BuildMemberReferenceExpr`,
            // `err_typecheck_member_reference_unknown` with the note at
            // the member (WP-1745).
            _ => self.member_reference_unknown(b, m, obj_ty, arrow, loc),
        }
    }

    /// `err_typecheck_member_reference_unknown` for member `m` of `b`,
    /// with the note at the member.
    fn member_reference_unknown(
        &mut self,
        b: ExprId,
        m: DeclId,
        obj_ty: QualType,
        arrow: bool,
        loc: Loc,
    ) -> ExprId {
        let text = self.decl_name_str(self.ast.decls.get(m).name());
        // An alias template's note is at its `using` (`conflict_loc`).
        let note =
            self.diag(DiagId::note_member_declared_named, self.conflict_loc(m)).arg(text.clone());
        let msg = self
            .diag(DiagId::sema_member_reference_unknown, loc)
            .arg(text)
            .arg(self.ty_arg(obj_ty))
            .arg(u8::from(arrow))
            .with_note(note);
        self.emit(msg);
        self.recover_err(&[b], loc)
    }

    /// A prvalue class object `e` materialized to an xvalue
    /// ([conv.rval]) for a member access.
    pub(crate) fn materialize_object(&mut self, e: ExprId) -> ExprId {
        let n = *self.ast.exprs.get(e);
        if n.value_category() != ValueCategory::PRValue
            || self.ast.types.as_record(n.ty()).is_none()
        {
            return e;
        }
        self.materialize_temporary(e, n.ty(), false)
    }

    /// The unnamed object `f` of an anonymous struct or union (an
    /// injected `IndirectField`'s first link) of the object `base`
    /// (a pointer for `arrow`) rebuilt by instantiation, which drops the
    /// pattern's implicit conversions: as for a named member, the
    /// pointer is converted to a prvalue ([expr.ref]/2, [conv.lval]), a
    /// prvalue object is materialized ([conv.rval]) and the object is
    /// converted to the class that declares `f` ([expr.ref]/7.2; clang
    /// `TreeTransform::RebuildMemberExpr` for an unnamed field:
    /// `PerformObjectMemberConversion`, `TemporaryMaterializationConversion`).
    pub(crate) fn anonymous_object_access(
        &mut self,
        base: ExprId,
        f: DeclId,
        arrow: bool,
        loc: Loc,
    ) -> ExprId {
        let b = if arrow { conv::decay(self, base) } else { self.materialize_object(base) };
        if self.is_err_expr(b) {
            return b;
        }
        let bt = self.ety(b);
        let ot = if arrow { self.pointee_sugared(bt).unwrap_or(bt) } else { bt };
        let q = self.ast.types.effective_quals(ot);
        let obj_class = self.ast.types.as_record(ot).map(|r| self.ast.definition(r).unwrap_or(r));
        let b = match (obj_class, self.declaring_class(f)) {
            (Some(c), Some(target)) => {
                self.object_to_class(b, arrow, c, q, target, q, CastKind::UncheckedDerivedToBase)
            }
            _ => b,
        };
        if self.is_err_expr(b) {
            return b;
        }
        self.field_access(b, f, q, arrow, loc)
    }

    /// clang 22 (`PerformObjectMemberConversion`): a field access
    /// qualified by its declaring class casts the object to the
    /// qualifier's type as written, which keeps its own qualifier
    /// (`d.::B::m` casts to `::B`, without the object's qualifiers;
    /// spec/sema.md §1.1). `None` at 19 and
    /// for any other qualifier.
    fn member_qualifier_type(
        &mut self,
        nns: Option<kiln_ast::NnsId>,
        target: DeclId,
    ) -> Option<QualType> {
        if self.clang_compat < 22 {
            return None;
        }
        let kiln_ast::types::Nns::Type { prefix, ty, .. } = self.ast.types.nns_view(nns?) else {
            return None;
        };
        let r = self.ast.types.as_record(ty)?;
        if self.ast.definition(r).unwrap_or(r) != self.ast.definition(target).unwrap_or(target) {
            return None;
        }
        Some(match prefix {
            Some(p) => self.ast.types.elaborated(TagKeyword::None, Some(p), ty),
            None => ty,
        })
    }

    /// A non-static member named `Q::m` with `Q` a base of the object's
    /// class other than `target` (the member's class): the object is
    /// converted to its `Q` subobject first, which picks one `target`
    /// subobject when the class has several ([class.member.lookup]/8,
    /// [expr.ref]/7; clang `PerformObjectMemberConversion`). The object
    /// and the class it now has; the object unchanged otherwise.
    #[allow(clippy::too_many_arguments, reason = "the object and both class types")]
    pub(crate) fn object_to_qualifier(
        &mut self,
        b: ExprId,
        arrow: bool,
        obj_class: DeclId,
        quals: Quals,
        nns: Option<kiln_ast::NnsId>,
        target: DeclId,
    ) -> (ExprId, DeclId) {
        let Some(nns) = nns else { return (b, obj_class) };
        let kiln_ast::types::Nns::Type { ty, .. } = self.ast.types.nns_view(nns) else {
            return (b, obj_class);
        };
        let Some(q) = self.ast.types.as_record(ty) else { return (b, obj_class) };
        let q = self.ast.definition(q).unwrap_or(q);
        if same_class(self, q, obj_class)
            || same_class(self, q, target)
            || !is_derived_from(self, obj_class, q)
        {
            return (b, obj_class);
        }
        let written = self.member_qualifier_type(Some(nns), q);
        let b = self.object_to_class_as(
            b,
            arrow,
            obj_class,
            quals,
            (q, written),
            quals,
            CastKind::UncheckedDerivedToBase,
        );
        (b, q)
    }

    /// Converts the object `b` (a pointer for `arrow`) of class
    /// `obj_class` with qualifiers `obj_q` to an object of its class or
    /// base class `target` with qualifiers `to_q`: a `NoOp` cast adding
    /// qualifiers, or a derived-to-base cast of kind `ck`
    /// (clang `PerformObjectMemberConversion` /
    /// `PerformImplicitObjectArgumentInitialization`).
    #[allow(clippy::too_many_arguments, reason = "the object and both class types")]
    fn object_to_class(
        &mut self,
        b: ExprId,
        arrow: bool,
        obj_class: DeclId,
        obj_q: Quals,
        target: DeclId,
        to_q: Quals,
        ck: CastKind,
    ) -> ExprId {
        self.object_to_class_as(b, arrow, obj_class, obj_q, (target, None), to_q, ck)
    }

    /// [`Self::object_to_class`] with the derived-to-base cast typed as
    /// `written` (the qualifier's type as written) when it is given.
    #[allow(clippy::too_many_arguments, reason = "the object and both class types")]
    pub(crate) fn object_to_class_as(
        &mut self,
        b: ExprId,
        arrow: bool,
        obj_class: DeclId,
        obj_q: Quals,
        (target, written): (DeclId, Option<QualType>),
        to_q: Quals,
        ck: CastKind,
    ) -> ExprId {
        let b = if arrow { b } else { self.materialize_object(b) };
        let loc = self.eloc(b);
        let vk =
            if arrow { ValueCategory::PRValue } else { self.ast.exprs.get(b).value_category() };
        let to_ty = |s: &mut Self, class: DeclId| {
            // clang converts to the bare `RecordType`, which prints scoped.
            let t = s.scoped_class_type(class);
            let t = if to_q.is_empty() { t } else { s.ast.types.qualify(t, to_q) };
            if arrow { s.ast.types.pointer_to(t) } else { t }
        };
        if same_class(self, obj_class, target) {
            if (obj_q & CV) == (to_q & CV) {
                return b;
            }
            let ty = to_ty(self, obj_class);
            // clang's `ImpCastExprToType` folds a no-op cast into the
            // one below it (the xvalue of an implicit move).
            let b = if !arrow
                && self.ast.exprs.get(b).kind() == ExprKind::ImplicitCastExpr
                && self.ast.exprs.cast_kind(b) == CastKind::NoOp
            {
                self.ast.exprs.operand(b)
            } else {
                b
            };
            return self.builder().cast(
                ExprKind::ImplicitCastExpr,
                CastKind::NoOp,
                b,
                ty,
                vk,
                None,
                loc,
                ExprFlags::NONE,
            );
        }
        match find_base(self, obj_class, target) {
            BaseSearch::Unique(p) => {
                if ck == CastKind::DerivedToBase {
                    let (d, t) = (self.tag_type(obj_class), self.tag_type(target));
                    self.check_base_access(d, t, &p, loc);
                }
                let list = path_list(self, &p);
                let ty = match written {
                    // clang's qualifier type carries no qualifiers.
                    Some(w) if arrow => self.ast.types.pointer_to(w),
                    Some(w) => w,
                    None => to_ty(self, target),
                };
                self.builder().cast(
                    ExprKind::ImplicitCastExpr,
                    ck,
                    b,
                    ty,
                    vk,
                    Some(list),
                    loc,
                    ExprFlags::NONE,
                )
            }
            BaseSearch::Ambiguous(paths) => {
                let d = self.tag_type(obj_class);
                let shown = ambiguous_paths_string(self, d, &paths);
                let msg = self
                    .diag(DiagId::sema_ambiguous_derived_to_base, loc)
                    .arg(self.ty_arg(d))
                    .arg(self.ty_arg(self.tag_type(target)))
                    .arg(shown);
                self.emit(msg);
                self.recover_err(&[b], loc)
            }
            BaseSearch::NotDerived => b,
        }
    }

    /// The implicit object argument `obj` (an object, not a pointer) of a
    /// call of the member operator function `m`, converted to `cv C` for
    /// `m`'s class `C` (clang `PerformImplicitObjectArgumentInitialization`
    /// after overload resolution checked the binding).
    pub(crate) fn operator_object(&mut self, obj: ExprId, m: DeclId) -> ExprId {
        let obj_ty = self.ety(obj);
        let Some(c) = self.ast.types.as_record(obj_ty) else { return obj };
        let obj_class = self.ast.definition(c).unwrap_or(c);
        let Some(declaring) = self.declaring_class(m) else { return obj };
        let (mq, rq) = self.method_object_quals(m);
        let oq = self.ast.types.effective_quals(obj_ty);
        let to_q = (oq & CV) | (mq & CV);
        // clang materializes a prvalue object as an lvalue unless `m` is
        // `&&`-qualified.
        let obj = if self.ast.exprs.get(obj).value_category() == ValueCategory::PRValue {
            self.materialize_temporary(obj, obj_ty, rq != RefQual::RValue)
        } else {
            obj
        };
        self.object_to_class(
            obj,
            false,
            obj_class,
            oq,
            declaring,
            to_q,
            CastKind::UncheckedDerivedToBase,
        )
    }

    /// A call whose callee is a bound non-static member function (a
    /// member access or `.*` / `->*`, [expr.call]/2), or names one with
    /// no object; `None` for other callees. `braced` as for
    /// [`Sema::convert_call_args`].
    /// `callee` with the member access `ignore_parens` finds in it
    /// replaced by `r` (the access with its object converted): the
    /// parentheses, `__extension__`, `__builtin_choose_expr` and `_Generic`
    /// around it are kept, as clang converts the object in place.
    fn rebuild_callee_wrappers(&mut self, callee: ExprId, r: ExprId) -> ExprId {
        let n = *self.ast.exprs.get(callee);
        match n.kind() {
            ExprKind::ParenExpr => {
                let x = self.rebuild_callee_wrappers(self.ast.exprs.operand(callee), r);
                let rp = self.ast.exprs.end_loc(callee).unwrap_or(n.loc());
                self.builder().paren(x, n.loc(), rp)
            }
            ExprKind::UnaryOperator if self.ast.exprs.unary_op(callee) == UnaryOp::Extension => {
                let x = self.rebuild_callee_wrappers(self.ast.exprs.operand(callee), r);
                let ty = self.ast.exprs.get(x).ty();
                self.builder().unary(UnaryOp::Extension, x, ty, n.loc(), ExprFlags::CANNOT_OVERFLOW)
            }
            ExprKind::ChooseExpr => {
                let Some(pick) = self.ast.exprs.choose_chosen(callee) else { return r };
                let [cond, lhs, rhs] = self.ast.exprs.choose_operands(callee);
                let x = self.rebuild_callee_wrappers(pick, r);
                let left = pick == lhs;
                let (lhs, rhs) = if left { (x, rhs) } else { (lhs, x) };
                let e = self.builder().choose_expr(cond, lhs, rhs, Some(left), n.loc());
                if let Some(end) = self.ast.exprs.end_loc(callee) {
                    self.builder().record_end_loc(e, end);
                }
                e
            }
            ExprKind::GenericSelectionExpr => {
                let Some(pick) = self.ast.exprs.selected_operand(callee) else { return r };
                let ctrl = self.ast.exprs.generic_control(callee, &self.ast.lists);
                let mut assocs = self.ast.exprs.generic_assocs(callee, &self.ast.lists);
                let Some(i) = assocs.iter().position(|a| a.expr == pick) else { return r };
                assocs[i].expr = self.rebuild_callee_wrappers(pick, r);
                let rp = self.ast.exprs.end_loc(callee).unwrap_or(n.loc());
                self.builder().generic_selection(ctrl, &assocs, Some(i), n.loc(), rp)
            }
            _ => r,
        }
    }

    pub(crate) fn try_member_call(
        &mut self,
        callee: ExprId,
        args: &[ExprId],
        braced: &mut [Option<InitList>],
        loc: Loc,
        rparen: Loc,
    ) -> Option<ExprId> {
        let mut kids = vec![callee];
        kids.extend_from_slice(args);
        let x = self.ignore_parens(callee);
        let resolved = self.ovl.resolved_member.take();
        if let Some(r) = self.member_refs.get(&x).copied()
            && r.error
            && self.kind_of(r.decl) == DeclKind::CXXMethod
        {
            self.member_refs.remove(&x);
            self.error(DiagId::sema_member_call_without_object, self.eloc(x));
            return Some(self.recover_err(&kids, loc));
        }
        if self.ety(callee) != QualType::BOUND_MEMBER {
            return None;
        }
        let n = *self.ast.exprs.get(x);
        let (call_callee, method, fn_ty) = match n.kind() {
            ExprKind::MemberExpr if self.has_explicit_object(self.ast.exprs.decl(x)) => {
                let m = self.ast.exprs.decl(x);
                let resolved = resolved == Some(x);
                return Some(self.explicit_object_call(x, m, args, braced, resolved, loc, rparen));
            }
            ExprKind::MemberExpr => {
                let m = self.ast.exprs.decl(x);
                self.check_pure_virtual_call_in_cdtor(x, m);
                let Some(mem) = self.bind_object_argument(x, m) else {
                    return Some(self.recover_err(&kids, loc));
                };
                // `(b.f)(…)` keeps its parentheses, and the GNU wrappers
                // `ignore_parens` looked through.
                let mem = if mem == x { callee } else { self.rebuild_callee_wrappers(callee, mem) };
                let fn_ty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
                (mem, Some(m), fn_ty)
            }
            ExprKind::BinaryOperator => {
                let kids2 = self.ast.exprs.children(x, &self.ast.lists);
                let rhs = kids2.get(1).copied().unwrap_or(x);
                let rt = self.ety(rhs);
                let Some((pointee, _)) = conv::scs::member_pointer_parts(self, rt) else {
                    return Some(self.recover_err(&kids, loc));
                };
                let lhs = kids2.first().copied().unwrap_or(x);
                let arrow = self.ast.exprs.binary_op(x) == BinaryOp::PtrMemI;
                self.check_ptrmem_call_quals(lhs, pointee, arrow, loc);
                (callee, None, pointee)
            }
            _ => return None,
        };
        // A method whose declaration was invalid (diagnosed there) has the
        // error type.
        if fn_ty == QualType::ERROR {
            return Some(self.recover_err(&kids, loc));
        }
        let Some(proto) = self.sugared_proto(fn_ty) else {
            unreachable!(
                "a bound member function has function type: the method's type, or the \
                 pointee of a pointer to member function (`BOUND_MEMBER` is given to no \
                 other member access)"
            );
        };
        let named = method.map(|d| CallCallee::method(d, true));
        let Some(conv_args) =
            self.convert_call_args(named, callee, args, braced, &proto, loc, rparen)
        else {
            if method.is_some() {
                self.note_call_recovery(Some(proto.ret()));
            }
            return Some(self.recover_err(&kids, loc));
        };
        if let Some(m) = method {
            // At the member's name, as clang's `MarkMemberReferenced`.
            let at = if n.kind() == ExprKind::MemberExpr { n.loc() } else { loc };
            // [basic.def.odr]/4: a pure virtual function named without a
            // qualifier is called virtually, which is no odr-use (clang
            // `MarkMemberReferenced` with `performsVirtualDispatch`); it
            // is only referenced (spec/abi.md "Emission query", the USED
            // contract).
            let virtual_pure = n.kind() == ExprKind::MemberExpr
                && self.ast.exprs.decl_ref_extra(x).is_none_or(|e| e.qualifier.is_none())
                && self.is_pure_virtual(m);
            if virtual_pure {
                self.ast.decls.set_flags(m, DeclFlags::REFERENCED);
                self.exc_spec_needed(m, at);
            } else if !self.in_unevaluated() || self.in_unevaluated_constant() {
                self.mark_function_named(m, at);
            } else {
                self.exc_spec_needed(m, at);
            }
            // WP-186: `format(printf, F, A)` (`F` and `A` count `this`).
            self.check_format_attr(m, &conv_args);
        }
        self.check_sme_call(proto.info(), rparen);
        let (ty, vk) = self.call_result(proto.ret(), loc);
        let call = self.builder().member_call(
            call_callee,
            &conv_args,
            ty,
            vk,
            loc,
            rparen,
            ExprFlags::NONE,
        );
        let call = self.maybe_bind_temporary(call);
        Some(match method {
            Some(m) => self.check_immediate_invocation(call, m, None),
            None => call,
        })
    }

    /// `obj.f(args)` for an explicit object member function `f` named by
    /// the member access `x` ([over.match.funcs.general]/4, P0847): an
    /// ordinary call of `f` whose first argument is the object expression
    /// (clang's `BuildCallToMemberFunction` with
    /// `isExplicitObjectMemberFunction`); `resolved` if overload
    /// resolution chose `f` (its `enable_if` conditions are checked).
    #[allow(clippy::too_many_arguments)]
    fn explicit_object_call(
        &mut self,
        x: ExprId,
        m: DeclId,
        args: &[ExprId],
        braced: &mut [Option<InitList>],
        resolved: bool,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        let n = *self.ast.exprs.get(x);
        let base = self.ast.exprs.operand(x);
        let obj = if n.has(ExprFlags::ARROW) {
            let at = self.begin_loc(base);
            self.builtin_unary(UnaryOp::Deref, base, at)
        } else {
            base
        };
        let mut kids = vec![obj];
        kids.extend_from_slice(args);
        let mut all_braced = Vec::with_capacity(braced.len() + 1);
        all_braced.push(None);
        all_braced.extend(braced.iter_mut().map(Option::take));
        self.explicit_object_call_with(m, n.loc(), &kids, &mut all_braced, resolved, loc, rparen)
    }

    /// A call of explicit object member function `m` rebuilt by a
    /// template instantiation (spec/sema-templates.md §6): `args` are
    /// the object argument and then the call's arguments, as the
    /// definition's call holds them; `name` is where the definition named
    /// `m`. clang's `TreeTransform` rebuilds it as a call of the function
    /// itself, which is how [`Self::explicit_object_call`] built it.
    pub(crate) fn rebuild_explicit_object_call(
        &mut self,
        m: DeclId,
        name: Loc,
        args: &[ExprId],
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        let mut braced = vec![None; args.len()];
        self.explicit_object_call_with(m, name, args, &mut braced, true, loc, rparen)
    }

    /// [`Self::explicit_object_call`] given the arguments `kids`, the
    /// object argument first, and where `m` is named.
    #[allow(clippy::too_many_arguments)]
    fn explicit_object_call_with(
        &mut self,
        m: DeclId,
        name: Loc,
        kids: &[ExprId],
        all_braced: &mut [Option<InitList>],
        resolved: bool,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        let obj = kids[0];
        let fn_ty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
        // The callee names the member function with no implicit object
        // (not an implicit member access, [expr.prim.id.general]/4).
        let nou = if self.in_unevaluated() { NonOdrUse::Unevaluated } else { NonOdrUse::None };
        let r = self.builder().decl_ref(m, fn_ty, name, None, nou, ExprFlags::NONE);
        if !self.in_unevaluated() || self.in_unevaluated_constant() {
            self.mark_function_named(m, name);
        } else {
            self.exc_spec_needed(m, name);
        }
        let Some(proto) = self.sugared_proto(fn_ty) else {
            return self.recover_err(kids, loc);
        };
        let f = conv::decay(self, r);
        let named = Some(CallCallee::method(m, !resolved));
        let conv_args = self.convert_call_args(named, r, kids, all_braced, &proto, loc, rparen);
        let Some(conv_args) = conv_args else {
            self.note_call_recovery(Some(proto.ret()));
            return self.recover_err(kids, loc);
        };
        if !self.check_lambda_explicit_object_call(m, self.begin_loc(obj)) {
            return self.recover_err(kids, loc);
        }
        let (ty, vk) = self.call_result(proto.ret(), loc);
        let call =
            self.builder().call(f, &conv_args, ty, vk, loc, rparen, ExprFlags::MEMBER_SYNTAX);
        let call = self.maybe_bind_temporary(call);
        self.check_immediate_invocation(call, m, Some(r))
    }

    /// [class.cdtor]/4 (spec/sema-class.md §4.11, clang
    /// `BuildCallToMemberFunction`): a virtual call of a pure virtual
    /// function `m` on `this` from a constructor or destructor has
    /// undefined behavior. The member access `x` must name `m` without a
    /// qualifier (a qualified name does not dispatch virtually).
    fn check_pure_virtual_call_in_cdtor(&mut self, x: ExprId, m: DeclId) {
        if !matches!(self.kind_of(self.ctx), DeclKind::CXXConstructor | DeclKind::CXXDestructor)
            || !self.ast.decls.function(self.ast.first(m)).is_some_and(|f| f.spec.is_pure())
            || self.member_refs.get(&x).is_some_and(|r| r.qualified)
        {
            return;
        }
        let mut base = self.ast.exprs.operand(x);
        while matches!(
            self.ast.exprs.get(base).kind(),
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr
        ) {
            base = self.ast.exprs.operand(base);
        }
        if self.ast.exprs.get(base).kind() != ExprKind::CXXThisExpr {
            return;
        }
        let dtor = u8::from(self.kind_of(self.ctx) == DeclKind::CXXDestructor);
        let Some(class) = self.ast.decls.get(m).ctx() else { return };
        let name = self.decl_arg(m);
        let at =
            self.ast.decls.cold.begin_loc.get(m).copied().unwrap_or(self.ast.decls.get(m).loc());
        let note = self.diag(DiagId::note_entity_declared_at, at).arg(name.clone());
        let d = self
            .diag(DiagId::sema_pure_virtual_call_in_cdtor, self.ast.exprs.get(base).loc())
            .arg(name)
            .arg(dtor)
            .arg(self.decl_arg(class))
            .with_note(note);
        self.emit(d);
    }

    /// The implicit object argument of a call of method `m` through the
    /// member access `x` ([over.match.funcs]/4-5, [dcl.init.ref]):
    /// checks the cv- and ref-qualifiers and rebuilds the access with the
    /// object converted to `cv C` (clang `PerformImplicitObjectArgumentInitialization`).
    fn bind_object_argument(&mut self, x: ExprId, m: DeclId) -> Option<ExprId> {
        let n = *self.ast.exprs.get(x);
        let arrow = n.has(ExprFlags::ARROW);
        let base = self.ast.exprs.operand(x);
        let bt = self.ety(base);
        let obj_ty = if arrow { self.ast.types.pointee(bt).unwrap_or(bt) } else { bt };
        let obj_class = self.ast.types.as_record(obj_ty)?;
        let obj_class = self.ast.definition(obj_class).unwrap_or(obj_class);
        let declaring = self.declaring_class(m)?;
        let fty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
        let (mq, rq) =
            self.ast.types.proto(fty).map_or((Quals::NONE, RefQual::None), |p| {
                (p.info().this_quals(), p.info().ref_qual())
            });
        let oq = self.ast.types.effective_quals(obj_ty);
        // [class.dtor]/5: a destructor can be invoked for a const,
        // volatile or const volatile object; its implicit object
        // parameter takes the object's cv-qualifiers (clang
        // `TryObjectArgumentInitialization`).
        let mq = if self.kind_of(m) == DeclKind::CXXDestructor { mq | (oq & CV) } else { mq };
        // Where the diagnostics below point: the object's first token,
        // found only on an error (finding it walks down a postfix chain,
        // so doing it for every call made `x.f().f()...` quadratic).
        let name = self.decl_name(m);
        let declared_here = |s: &Self| {
            s.diag(DiagId::note_entity_declared_here, s.ast.decls.get(m).loc())
                .arg(format!("'{name}'"))
        };
        let rvalue = !arrow && self.ast.exprs.get(base).value_category() != ValueCategory::LValue;
        let bad_ref = match rq {
            RefQual::LValue => rvalue && (mq & CV) != Quals::CONST,
            RefQual::RValue => !rvalue,
            RefQual::None => false,
        };
        if bad_ref {
            let msg = self
                .diag(DiagId::sema_member_fn_ref_qual_mismatch, self.begin_loc(base))
                .arg(self.decl_name(m))
                .arg(u8::from(rvalue))
                .arg(u8::from(rq == RefQual::RValue))
                .with_note(declared_here(self));
            self.emit(msg);
            return None;
        }
        // An object in an address space initializes no implicit object
        // parameter (clang `err_member_function_call_bad_type`, from
        // `PerformImplicitObjectArgumentInitialization`).
        if self.ast.types.addr_space(obj_ty) != kiln_ast::types::AddrSpace::DEFAULT {
            let cty = self.ast.decls.get(declaring).ty().unwrap_or(QualType::ERROR);
            let param = self.ast.types.qualify(cty, mq & CV);
            let msg = self
                .diag(DiagId::sema_member_fn_object_address_space, self.begin_loc(base))
                .arg(self.ty_arg(param))
                .arg(self.ty_arg(obj_ty));
            self.emit(msg);
            return None;
        }
        let dropped = (oq & CV) - mq;
        if !dropped.is_empty() {
            let msg = self
                .diag(DiagId::sema_member_fn_drops_quals, self.begin_loc(base))
                .arg(self.decl_name(m))
                .arg(self.ty_arg(obj_ty))
                .arg(dropped.to_string())
                .with_note(declared_here(self));
            self.emit(msg);
            return None;
        }
        let to_q = (oq & CV) | (mq & CV);
        let nns = self.ast.exprs.decl_ref_extra(x).and_then(|e| e.qualifier);
        let (via, obj_class) = self.object_to_qualifier(base, arrow, obj_class, oq, nns, declaring);
        if self.is_err_expr(via) {
            return None;
        }
        let b = self.object_to_class(
            via,
            arrow,
            obj_class,
            oq,
            declaring,
            to_q,
            CastKind::UncheckedDerivedToBase,
        );
        if self.is_err_expr(b) {
            return None;
        }
        if b == base {
            return Some(x);
        }
        let extra = self.ast.exprs.decl_ref_extra(x).copied();
        let r = self.build_member_expr(b, m, QualType::BOUND_MEMBER, arrow, n.loc(), extra);
        // A member splice stays one (substituted from its member).
        if n.has(ExprFlags::SPLICED) {
            self.ast.exprs.set_member_spliced(r);
        }
        // Preserve a destructor's written destroyed type across derived-to-base
        // or qualification object conversions (WP-4715).
        if let Some(ty) = self.ast.exprs.dtor_written_type(x) {
            self.builder().set_dtor_written_type(r, ty);
        }
        // A base-class destructor call can have a new callee after the
        // object conversion. Keep the resolved qualifier with its begin
        // location, which keep_template_id_end copies below (WP-6864).
        if self.kind_of(m) == DeclKind::CXXDestructor
            && let Some(&nns) = self.ast.templates.expr_nns.get(x)
        {
            let _ = self.ast.templates.expr_nns.insert(r, nns);
        }
        // The name's written extent (`a.operator==`, `B::f`).
        self.keep_template_id_end(x, r);
        Some(r)
    }

    /// `l .* r` / `l ->* r` ([expr.mptr.oper]).
    pub(crate) fn act_on_ptr_mem(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        let arrow = op == BinaryOp::PtrMemI;
        let spelling = op.spelling();
        let r2 = conv::decay(self, r);
        let Some((pointee, class)) = conv::scs::member_pointer_parts(self, self.ety(r2)) else {
            let msg = self
                .diag(DiagId::sema_ptrmem_rhs_not_member_pointer, loc)
                .arg(spelling)
                .arg(self.ty_arg(self.ety(r)));
            self.emit(msg);
            return self.recover_err(&[l, r], loc);
        };
        let class = conv::scs::class_decl(self, class);
        let class = class.map(|c| self.ast.definition(c).unwrap_or(c));
        let l2 = if arrow { conv::decay(self, l) } else { l };
        let lt = self.ety(l2);
        let obj_ty = if arrow {
            self.ast.types.is_pointer(lt).then(|| self.pointee_sugared(lt)).flatten()
        } else {
            Some(lt)
        };
        let obj = obj_ty.and_then(|t| {
            let c = self.ast.types.as_record(t)?;
            Some((t, self.ast.definition(c).unwrap_or(c)))
        });
        let (Some((obj_ty, mut obj_class)), Some(class)) = (obj, class) else {
            return self.ptrmem_lhs_error(spelling, arrow, l, r, loc);
        };
        // The base check needs the object's class complete, which
        // instantiates a class template specialization ([temp.inst]/2;
        // clang's `RequireCompleteType` before `IsDerivedFrom`).
        // An incomplete class gets the error with its forward-declaration
        // note (none after an undefined template's own error).
        if obj_class != class {
            if !self.require_complete(obj_ty, loc) {
                let msg = self
                    .diag(DiagId::sema_ptrmem_lhs_incompatible, loc)
                    .arg(spelling)
                    .arg(u8::from(arrow))
                    .arg(self.ty_arg(self.ety(l)));
                self.emit(self.incomplete_note(msg, obj_ty));
                return self.recover_err(&[l, r], loc);
            }
            obj_class = self.ast.definition(obj_class).unwrap_or(obj_class);
        }
        if !self.derived_inclusive(obj_class, class) {
            return self.ptrmem_lhs_error(spelling, arrow, l, r, loc);
        }
        let oq = self.ast.types.effective_quals(obj_ty);
        let l3 = self.object_to_class(l2, arrow, obj_class, oq, class, oq, CastKind::DerivedToBase);
        if self.is_err_expr(l3) {
            return self.recover_err(&[l3, r2], loc);
        }
        if let Some(p) = self.ast.types.proto(pointee).copied() {
            self.check_ptrmem_ref_qual(p.info(), arrow, l3, r, loc);
            return self.builder().ptr_mem(
                op,
                l3,
                r2,
                QualType::BOUND_MEMBER,
                ValueCategory::PRValue,
                loc,
            );
        }
        let q = oq & CV;
        let ty = if q.is_empty() { pointee } else { self.ast.types.qualify(pointee, q) };
        let vk = if arrow || self.ast.exprs.get(l3).value_category() == ValueCategory::LValue {
            ValueCategory::LValue
        } else {
            ValueCategory::XValue
        };
        self.builder().ptr_mem(op, l3, r2, ty, vk, loc)
    }

    /// [expr.mptr.oper]/6 via [over.match.funcs]: the object of a call
    /// through a pointer to member function is no more cv-qualified than
    /// the function (clang's `err_pointer_to_member_call_drops_quals`, at
    /// the call's `(`; the call is still built).
    fn check_ptrmem_call_quals(&mut self, obj: ExprId, fn_ty: QualType, arrow: bool, lparen: Loc) {
        let Some(p) = self.ast.types.proto(fn_ty).copied() else { return };
        let ot = self.ety(obj);
        let ot = if arrow { self.pointee_sugared(ot).unwrap_or(ot) } else { ot };
        let oq = self.ast.types.effective_quals(ot) & CV;
        let diff = oq - (p.info().this_quals() & CV);
        if diff.is_empty() {
            return;
        }
        let s = crate::class::members::method_quals_spelling(diff, RefQual::None);
        let many = u8::from(s.contains(' '));
        let msg = self
            .diag(DiagId::sema_ptrmem_call_drops_quals, lparen)
            .arg(self.ty_arg(fn_ty))
            .arg(s)
            .arg(many);
        self.emit(msg);
    }

    /// [expr.mptr.oper]/6: a `&&`-qualified member function is called
    /// only on an rvalue object, a `&`-qualified one only on an lvalue
    /// (C++20 also allows `const &` on an rvalue). clang diagnoses and
    /// keeps the expression (a SFINAE error in a substitution).
    fn check_ptrmem_ref_qual(
        &mut self,
        info: kiln_ast::types::FuncInfo,
        arrow: bool,
        obj: ExprId,
        r: ExprId,
        loc: Loc,
    ) {
        use kiln_ast::types::RefQual;
        let lvalue = self.ast.exprs.get(obj).value_category() == ValueCategory::LValue;
        let which = match info.ref_qual() {
            RefQual::None => return,
            RefQual::LValue => {
                let q = info.this_quals() & CV;
                if arrow || lvalue {
                    return;
                }
                if q == Quals::CONST {
                    let id = if self.std < kiln_lex::Std::Cxx20 {
                        DiagId::ext_pointer_to_const_ref_member_on_rvalue
                    } else {
                        DiagId::sema_ptrmem_const_ref_rvalue_compat
                    };
                    self.emit(self.diag(id, loc));
                    return;
                }
                1u8
            }
            RefQual::RValue => {
                if !arrow && !lvalue {
                    return;
                }
                0u8
            }
        };
        let msg = self
            .diag(DiagId::sema_ptrmem_value_classify, loc)
            .arg(self.ty_arg(self.ety(r)))
            .arg(which);
        self.emit(msg);
    }

    fn ptrmem_lhs_error(
        &mut self,
        spelling: &str,
        arrow: bool,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        let msg = self
            .diag(DiagId::sema_ptrmem_lhs_incompatible, loc)
            .arg(spelling)
            .arg(u8::from(arrow))
            .arg(self.ty_arg(self.ety(l)));
        self.emit(msg);
        self.recover_err(&[l, r], loc)
    }

    /// `&C::m` ([expr.unary.op]/3): a pointer to member of `m`'s class, if
    /// `e` is a qualified name of a non-static member.
    pub(crate) fn member_pointer_of(&mut self, e: ExprId, loc: Loc) -> Option<ExprId> {
        let r = *self.member_refs.get(&e)?;
        if !r.qualified {
            return None;
        }
        let d = r.decl;
        let class = self.declaring_class(d)?;
        self.member_refs.remove(&e);
        if matches!(self.kind_of(d), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            let at = self.eloc(e);
            self.resolve_exc_for_type(d, at);
        }
        let declared = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        // [dcl.mptr]/3: there is no pointer to member of reference type
        // (clang `err_cannot_form_pointer_to_member_of_reference_type`).
        if self.ast.types.is_reference(declared) {
            let msg = self
                .diag(DiagId::sema_ptrmem_reference_member, loc)
                .arg(self.decl_name(d))
                .arg(self.ty_arg(declared));
            self.emit(msg);
            return Some(self.recover_err(&[e], loc));
        }
        // [class.bit]/3: there are no pointers to bit-fields (clang's
        // `err_typecheck_address_of` "bit-field" for `&C::b`, an
        // anonymous member's too).
        let field = match self.kind_of(d) {
            DeclKind::IndirectField => {
                self.ast.lists.iter::<DeclId>(self.ast.indirect_field_chain(d)).last()
            }
            _ => Some(d),
        };
        if field.and_then(|f| self.ast.decls.field(f)).is_some_and(|f| f.bit_width.is_some()) {
            self.error(DiagId::sema_addrof_bitfield, loc);
            return Some(self.recover_err(&[e], loc));
        }
        let operand = if self.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr {
            e
        } else {
            let nou = if self.in_unevaluated() { NonOdrUse::Unevaluated } else { NonOdrUse::None };
            let at = self.eloc(e);
            // The qualifier as written and any using-shadow stay on the
            // operand (clang's `DeclRefExpr`), so that instantiation forms
            // `&C::m` again rather than the implicit member access
            // `this->C::m` and the shadow is preserved (WP-3731).
            let extra = self.ast.exprs.decl_ref_extra(e).and_then(|x| {
                (x.qualifier.is_some() || x.template_args.is_some() || x.found_decl.is_some())
                    .then_some(*x)
            });
            let x = self.builder().decl_ref(d, declared, at, extra, nou, ExprFlags::NONE);
            // The qualifier's begin and template-id's end: recorded on the
            // pending reference, or on the access an overload set resolved to
            // (`&B::f` / `&B::mt<int>` of an overloaded or templated member),
            // spec/ast.md §21.
            if let Some(b) = r.begin {
                let _ = self.ast.templates.expr_begin.insert(x, b);
            }
            self.keep_template_id_end(e, x);
            if let Some(&ule) = self.ovl.template_id_refs.get(&e) {
                let _ = self.ovl.template_id_refs.insert(x, ule);
                if let Some(entry) = self.written_walk_prov.spec_repoints.remove(&e) {
                    self.written_walk_prov.spec_repoints.insert(x, entry);
                }
            }
            x
        };
        // A conversion function is a member function too: `&S::operator
        // int*` odr-uses (and instantiates) it ([basic.def.odr]/7). A pure
        // virtual function is not named by an expression that forms a
        // pointer to member ([basic.def.odr]/4), so it is only referenced
        // (clang `MarkDeclRefReferenced`: no odr-use of a virtual method
        // that may be dispatched virtually).
        if matches!(self.kind_of(d), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            let at = self.eloc(e);
            if self.is_pure_virtual(d) {
                self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
                self.exc_spec_needed(d, at);
                self.note_immediate_ref(operand, d);
            } else if !self.in_unevaluated() {
                if let Some(&ule) = self.ovl.template_id_refs.get(&operand) {
                    if self.in_template() {
                        self.exc_spec_needed(d, at);
                        self.defer_template_def_id_use(ule, operand, d, at, true);
                    } else {
                        self.defer_template_id_use(ule, operand, d, at, true);
                    }
                } else {
                    self.mark_function_named(d, at);
                    self.note_immediate_ref(operand, d);
                }
            } else {
                self.exc_spec_needed(d, at);
                if self.in_unevaluated_constant()
                    && !self.ovl.template_id_refs.contains_key(&operand)
                {
                    self.mark_function_named(d, at);
                }
                self.note_immediate_ref(operand, d);
            }
        }
        // [expr.unary.op]/3.1: `&C::f` of an explicit object member
        // function is an ordinary pointer to function.
        let mp = if self.has_explicit_object(d) {
            self.ast.types.pointer_to(declared)
        } else {
            // [temp.dep.type]/1: in a class template's pattern the class
            // is the current instantiation, its injected-class-name type
            // `X<P...>` (clang's `getTypeDeclType` of the parent), which
            // instantiation substitutes.
            let class_ty = self.this_class_type(class).ty();
            self.ast.types.member_pointer(declared, class_ty)
        };
        Some(self.builder().unary(UnaryOp::AddrOf, operand, mp, loc, ExprFlags::CANNOT_OVERFLOW))
    }

    /// Reports the names of non-static members used without an object
    /// ([expr.prim.id.general]/4) at the end of a full-expression; true
    /// if one was reported.
    ///
    /// Every pending reference is flushed, including those of an
    /// enclosing full-expression still being parsed when a nested one
    /// ends (a template argument's constant expression, a lambda body's
    /// statement). That is only an ordering difference: a pending
    /// reference with `error` set is ill-formed whatever follows (the
    /// uses it could still become, `&C::m` and an unevaluated operand,
    /// either cannot enclose a nested full-expression or clear `error`
    /// when the reference is formed), and the nested and enclosing
    /// expressions share one SFINAE context. WP-445 found no program
    /// whose answer changes, so it is left as is (spec/sema.md §3,
    /// members named without an object). An implicit instantiation is
    /// not such a nested full-expression: [`Sema::in_inst_context`] sets
    /// the pending references aside, so completing an associated class
    /// for a lookup neither reports nor consumes them.
    pub(crate) fn flush_member_refs(&mut self) -> bool {
        if self.member_refs.is_empty() {
            return false;
        }
        let refs = self.member_refs.drain().collect();
        self.report_member_refs(refs)
    }

    fn report_member_refs(&self, mut refs: Vec<(ExprId, MemberRef)>) -> bool {
        refs.sort_by_key(|(e, _)| e.index());
        let in_static = self.func.as_ref().is_some_and(|f| self.is_static_method(f.decl));
        // [expr.prim.this]/2: no `this` in an explicit object member
        // function either (clang `err_invalid_member_use_in_method`).
        let explicit_obj = self.func.as_ref().is_some_and(|f| self.has_explicit_object(f.decl));
        let mut reported = false;
        for (e, r) in refs {
            if !r.error {
                continue;
            }
            let loc = self.eloc(e);
            let msg = if self.kind_of(r.decl) == DeclKind::CXXMethod {
                self.diag(DiagId::sema_member_call_without_object, loc)
            } else if in_static || explicit_obj {
                self.diag(DiagId::sema_invalid_member_in_static, loc)
                    .arg(self.decl_name(r.decl))
                    .arg(u8::from(!in_static))
            } else {
                self.diag(DiagId::sema_invalid_nonstatic_member_use, loc)
                    .arg(self.decl_name(r.decl))
            };
            self.emit(msg);
            reported = true;
        }
        reported
    }

    /// Reports pending references built after the expression arena held
    /// `mark` expressions. An enclosing expression's references keep waiting.
    pub(crate) fn flush_member_refs_since(&mut self, mark: usize) -> bool {
        if self.member_refs.is_empty() {
            return false;
        }
        let refs = self.member_refs.extract_if(|e, _| e.index() as usize > mark).collect();
        self.report_member_refs(refs)
    }

    /// Reports an objectless non-static member function once its use
    /// cannot form a pointer-to-member. The caller recovers the operand
    /// before other checks can diagnose its function type.
    pub(crate) fn reject_objectless_method(&mut self, e: ExprId) -> bool {
        let x = self.ignore_parens(e);
        let pending = self
            .member_refs
            .get(&x)
            .is_some_and(|r| r.error && self.kind_of(r.decl) == DeclKind::CXXMethod);
        if pending {
            self.member_refs.remove(&x);
        } else if let Some((overload, false)) = self.overload_operand(e) {
            let candidates = self.ule_candidates(overload);
            if candidates.is_empty()
                || candidates
                    .iter()
                    .any(|&(d, _)| !self.is_instance_member(self.templated_or_self(d)))
            {
                return false;
            }
        } else {
            return false;
        }
        self.error(DiagId::sema_member_call_without_object, self.eloc(x));
        true
    }

    /// A bound member function (or member overload set) `e` used other
    /// than as a callee ([expr.ref]/7.3.2), recovered as clang's
    /// `tryToRecoverWithCall` does: "must be called" is reported, and
    /// when it carries the "did you mean to call it with no arguments?"
    /// hint (outside a SFINAE context) the expression becomes that
    /// zero-argument call, so what follows is checked against its result
    /// (`int *p = g.f;` is then "cannot initialize ... with an rvalue of
    /// type 'int'"). Otherwise an erroneous expression. spec/sema.md
    /// §1.2 (WP-832).
    pub(crate) fn recover_not_called(&mut self, e: ExprId) -> ExprId {
        self.recover_not_called_as(e, false)
    }

    /// [`Self::recover_not_called`]; `again` as in
    /// [`Self::diagnose_member_set_not_called_at`]: placeholder deduction
    /// reports it on a copy, and the initialization reports it again.
    pub(crate) fn recover_not_called_as(&mut self, e: ExprId, again: bool) -> ExprId {
        let x = self.ignore_parens(e);
        let callable = if let Some(m) = self.member_overload(e) {
            let at = self.paren_loc_of(e, m);
            self.diagnose_member_set_not_called_at(m, again, at)
        } else {
            self.diagnose_bound_member_as(e, again)
        };
        let loc = self.eloc(x);
        if !callable {
            return self.recover_err(&[e], loc);
        }
        // Resolving the call consumes a member overload set; the copy
        // deduction reports on keeps it for the initialization.
        let kept = if again {
            self.member_overload(e).and_then(|m| Some((m, self.ovl.members.get(&m)?.clone())))
        } else {
            None
        };
        let end = self.expr_end_loc(e);
        let call = self.act_on_call(e, &[], end, end);
        if let Some((m, set)) = kept {
            let _ = self.ovl.members.insert(m, set);
        }
        call
    }

    /// clang's `CheckPlaceholderExpr` for a bound member function operand
    /// of an operator, cast, member access, braced list or deduction: the
    /// [`Self::recover_not_called`] call, else `e` unchanged (an overload
    /// set waits for its target, [over.over]/1).
    pub(crate) fn recover_bound_member(&mut self, e: ExprId) -> ExprId {
        if self.ast.exprs.get(e).ty() == QualType::BOUND_MEMBER {
            self.recover_not_called(e)
        } else {
            e
        }
    }

    /// A bound member function used other than as a callee
    /// ([expr.ref]/7.3.2); reports clang's "must be called". True when
    /// the hint to call it with no arguments was given, which clang
    /// recovers by calling it ([`Self::recover_not_called`]); never in a
    /// SFINAE context, where clang tries no call.
    pub(crate) fn diagnose_bound_member(&mut self, e: ExprId) -> bool {
        self.diagnose_bound_member_as(e, false)
    }

    fn diagnose_bound_member_as(&mut self, e: ExprId, again: bool) -> bool {
        let x = self.ignore_parens(e);
        if self.ast.exprs.get(x).kind() == ExprKind::CXXPseudoDestructorExpr {
            let msg = self.diag(DiagId::sema_pseudo_dtor_not_called, self.begin_loc(x));
            self.emit(msg);
            return false;
        }
        let no_args = !self.inst.stack.is_sfinae()
            && match self.ast.exprs.get(x).kind() {
                // No hint on a type-dependent access, as for a member
                // overload set (`diagnose_member_set_not_called_at`).
                ExprKind::MemberExpr => {
                    let m = self.ast.exprs.decl(x);
                    let base = self.ast.exprs.operand(x);
                    self.ast.decls.function(m).is_some()
                        && self.fn_min_args(m) == 0
                        && !self.ast.exprs.get(base).is_type_dependent()
                        && !self.is_dependent_type(self.ast.exprs.get(base).ty())
                }
                // `obj.*pmf` / `ptr->*pmf`: the hint follows the pointee
                // function type (clang's `tryExprAsCall`).
                ExprKind::BinaryOperator => {
                    let [_, r] = self.ast.exprs.operands(x);
                    let rt = self.ast.types.canonical(self.ast.exprs.get(r).ty()).ty();
                    match self.ast.types.view(rt) {
                        TypeView::MemberPointer { pointee, .. } => {
                            match self.ast.types.view(self.ast.types.canonical(pointee).ty()) {
                                TypeView::Function(p) => p.num_params() == 0 && !p.variadic(),
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
        let msg =
            self.diag(DiagId::sema_bound_member_not_called, self.eloc(e)).arg(u8::from(no_args));
        let msg = if again { msg.allow_duplicate() } else { msg };
        // A member template-id resolved early (`C::tm<long>` with an
        // implicit object) is still an overload set to clang, whose
        // declarations it lists as possible targets.
        let notes: Vec<Diag> = self
            .ovl
            .template_id_refs
            .get(&x)
            .map(|&u| self.ast.unresolved_decls(u))
            .unwrap_or_default()
            .into_iter()
            .map(|d| self.diag(DiagId::note_possible_target, self.ast.decls.get(d).loc()))
            .collect();
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
        no_args
    }

    /// Assignment to a member of `*this` in a const member function
    /// ([class.this]/1): clang's diagnostic; true if it applies.
    pub(crate) fn diagnose_const_this_member(&mut self, e: ExprId, loc: Loc) -> bool {
        let x = self.ignore_parens(e);
        if self.ast.exprs.get(x).kind() != ExprKind::MemberExpr {
            return false;
        }
        let field = self.ast.exprs.decl(x);
        let declared = self.ast.decls.get(field).ty().unwrap_or(QualType::ERROR);
        if self.ast.types.effective_quals(declared).is_const() {
            return false;
        }
        let mut b = self.ast.exprs.operand(x);
        loop {
            let k = self.ast.exprs.get(b).kind();
            if k.is_cast() || k == ExprKind::ParenExpr {
                b = self.ast.exprs.operand(b);
            } else {
                break;
            }
        }
        if self.ast.exprs.get(b).kind() != ExprKind::CXXThisExpr {
            return false;
        }
        let Some(mut f) = self.func.as_ref().map(|f| f.decl) else { return false };
        // In a lambda, `this` is the enclosing member function's
        // (spec/sema-lambda.md §3): the diagnostic names that function,
        // and only if it is const (a `*this` copy is const otherwise).
        let mut in_lambda = false;
        while let Some(l) = self.lambda_of_call_op(f) {
            let closure = self.ast.exprs.lambdas.get(l).closure;
            let Some(p) = self.ast.decls.get(closure).ctx() else { return false };
            f = p;
            in_lambda = true;
        }
        if !matches!(self.kind_of(f), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            return false;
        }
        if in_lambda {
            let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
            let konst = self
                .ast
                .types
                .proto(self.ast.types.canonical(fty))
                .is_some_and(|p| p.info().this_quals().is_const());
            if !konst {
                return false;
            }
        }
        let msg = self.diag(DiagId::sema_const_member_assign, loc).arg(self.decl_name(f));
        let note = self
            .diag(DiagId::note_member_fn_declared_const, self.ast.decls.get(f).loc())
            .arg(self.qualified_decl_name(f));
        self.emit(msg.with_note(note));
        true
    }
}
