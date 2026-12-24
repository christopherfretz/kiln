//! Strictly deny-by-default structural signature certifier for
//! [`crate::exact_map::DeclMap`] (spec/ast.md §4.3.3, WP-3994 Stage 1).
//!
//! Compares every candidate declaration pair `(old_d in P, new_d in P')`
//! directly on canonical AST structure (Tier-1 identity: declared types,
//! qualifiers, storage/linkage/specifier bits, `abi_tag`, template parameter
//! lists, constraints, specialization arguments, using target sets and
//! qualifiers, constant values, and dependent signature expressions) against
//! the current dense correspondence `R` (`r_fwd: &[u32]`), with per-sweep
//! dense type memoization.
//!
//! Every [`DeclKind`], [`TypeView`], [`ExprKind`], [`ArgView`], and [`Nns`]
//! match is strictly deny-by-default: nothing without an explicit proof of
//! equivalence returns [`SigCheck::Equal`].
#![warn(missing_docs)]

use crate::Ast;
use crate::attr::{AttrKind, AttrNode};
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::{
    DeclFlags, DeclKind, DefinitionBits, EnumData, FieldData, FnStorage, FriendTarget,
    NamespaceData, ParamData, VarStorage,
};
use crate::exact_map::is_synthesized_decl;
use crate::expr::{ExprFlags, ExprKind as EK, TypeidOperand};
use crate::ids::{
    AnnId, ArgListId, AttrId, ConstValueId, DeclId, ExprId, ListId, NnsId, ProfileId, QualType,
    RawId, ReflectionId, TemplateNameId, TemplateParamListId, TypeId,
};
use crate::names::DeclNameView;
use crate::reflect::Reflectee;
use crate::templates::{Requirement, SpecKind};
use crate::types::{
    ArgView, ExprOperand, Nns, TemplateName, TypeFlags, TypeKind, TypeOfOperand, TypeView,
};
use kiln_source::symbol::Symbol;

/// Maximum structural recursion depth before denying as
/// [`SigCheck::ReferentUnmapped`].
pub(crate) const MAX_DEPTH: u32 = 48;

/// Maximum depth at which canonical type pairs are read/written in the
/// per-sweep dense type memo (safe margin below [`MAX_DEPTH`]).
const MEMO_MAX_DEPTH: u32 = 8;

/// Three-valued outcome of certifying `I-sig` for a candidate pair `(old_d, new_d)`
/// against the current correspondence `R`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SigCheck {
    /// Signatures are structurally identical under `R`.
    Equal,
    /// Concrete semantic/structural difference between `P` and `P'` (or a
    /// referenced entity `e` in `P` IS in `R` with an image `!= e'`).
    SignatureChanged,
    /// Could not certify equivalence because a referenced entity in `P` has no
    /// correspondence in `R`, or the recursion depth cap / an uncertifiable
    /// construct was reached.
    ReferentUnmapped,
}

impl SigCheck {
    #[inline]
    pub(crate) const fn from_bool(ok: bool) -> Self {
        if ok { Self::Equal } else { Self::SignatureChanged }
    }

    /// Combines two independent checks: [`Self::SignatureChanged`] wins over
    /// [`Self::ReferentUnmapped`], which wins over [`Self::Equal`].
    #[inline]
    pub(crate) const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::SignatureChanged, _) | (_, Self::SignatureChanged) => Self::SignatureChanged,
            (Self::ReferentUnmapped, _) | (_, Self::ReferentUnmapped) => Self::ReferentUnmapped,
            (Self::Equal, Self::Equal) => Self::Equal,
        }
    }

    #[inline]
    fn to_u8(self) -> u8 {
        match self {
            Self::Equal => 1,
            Self::SignatureChanged => 2,
            Self::ReferentUnmapped => 3,
        }
    }

    #[inline]
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Equal),
            2 => Some(Self::SignatureChanged),
            3 => Some(Self::ReferentUnmapped),
            _ => None,
        }
    }
}

/// One slot in the per-sweep dense canonical-type memo table, indexed by `P`
/// canonical `TypeId` raw index.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TypeMemoSlot {
    /// Sweep generation stamp (`0` = empty).
    epoch: u32,
    /// Canonical `P'` `TypeId` raw value compared against this `P` `TypeId`.
    new_ty: u32,
    /// Cached [`SigCheck`] encoded via [`SigCheck::to_u8`].
    verdict: u8,
}

impl TypeMemoSlot {
    pub(crate) const EMPTY: Self = Self { epoch: 0, new_ty: 0, verdict: 0 };
}

/// Certifies `I-sig` for candidate pair `(old_d, new_d)` under the current
/// dense correspondence `r_fwd` (`old_d.index() -> new_d.index()`, `0` = absent)
/// using per-sweep `type_memo` stamped with `memo_gen`.
pub(crate) fn certify_decl_pair(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_d: DeclId,
    new_d: DeclId,
) -> SigCheck {
    let mut eq = SemEquiv {
        old_ast,
        new_ast,
        r_fwd,
        type_memo,
        memo_gen,
        use_memo: true,
        active_fn: None,
        active_pairs: Vec::new(),
        hit_depth_cap: false,
        first_unmapped_referent: None,
    };
    eq.decl_compatible(old_d, new_d, 0)
}

/// Like [`certify_decl_pair`], bypassing the per-sweep type memo so the first
/// unmapped referent `DeclId` encountered during `I-sig` checking is returned
/// for deterministic `UnmappedReason::ReferentUnmapped { referent, read }`
/// reporting.
pub(crate) fn certify_decl_pair_with_ref(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_d: DeclId,
    new_d: DeclId,
) -> (SigCheck, Option<DeclId>) {
    let mut eq = SemEquiv {
        old_ast,
        new_ast,
        r_fwd,
        type_memo,
        memo_gen,
        use_memo: false,
        active_fn: None,
        active_pairs: Vec::new(),
        hit_depth_cap: false,
        first_unmapped_referent: None,
    };
    let check = eq.decl_compatible(old_d, new_d, 0);
    (check, eq.first_unmapped_referent)
}

/// Certifies that constant values `(old_v in P, new_v in P')` are structurally
/// equal under the current correspondence `r_fwd` (`R-equal` / stored-value
/// comparison).
#[allow(clippy::too_many_arguments)]
pub(crate) fn certify_const_value_pair(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_v: ConstValueId,
    new_v: ConstValueId,
) -> SigCheck {
    let mut eq = SemEquiv {
        old_ast,
        new_ast,
        r_fwd,
        type_memo,
        memo_gen,
        use_memo: true,
        active_fn: None,
        active_pairs: Vec::new(),
        hit_depth_cap: false,
        first_unmapped_referent: None,
    };
    eq.same_const_value(old_v, new_v, 0)
}

/// Certifies that optional storage types `(old_ty in P, new_ty in P')` (such as
/// an enum's underlying integer type, preserving layout-attributed typedef/alias
/// sugar) are layout-stable under the current correspondence `r_fwd`.
///
/// Returns `Ok(())` when stable, or `Err(blame)` naming the first unstable
/// declaration encountered.
#[allow(clippy::too_many_arguments)]
pub(crate) fn certify_opt_storage_type_layout_stable(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_ty: Option<QualType>,
    new_ty: Option<QualType>,
) -> Result<(), Option<DeclId>> {
    let mut eq = SemEquiv {
        old_ast,
        new_ast,
        r_fwd,
        type_memo,
        memo_gen,
        use_memo: true,
        active_fn: None,
        active_pairs: Vec::new(),
        hit_depth_cap: false,
        first_unmapped_referent: None,
    };
    eq.opt_storage_type_layout_stable(old_ty, new_ty, 0)
}

/// Certifies Rule `R-record` for a complete record definition pair
/// `(old_rec in P, new_rec in P')` under the current correspondence `r_fwd`:
/// the member and base lists correspond 1-to-1 in order, layout-affecting
/// record/field flags and attributes match, and every type occupying storage in
/// the record (by-value fields through arrays, bases, bit-field widths,
/// underlying types of enum fields — NOT pointers or references) is stable.
///
/// Returns `Ok(())` when stable, or `Err(blame)` naming the first unstable
/// member/subobject declaration (if any) for Stage D attribution.
#[allow(clippy::too_many_arguments)]
pub(crate) fn certify_record_layout_stable(
    old_ast: &Ast,
    new_ast: &Ast,
    r_fwd: &[u32],
    type_memo: &mut [TypeMemoSlot],
    memo_gen: u32,
    old_rec: DeclId,
    new_rec: DeclId,
) -> Result<(), Option<DeclId>> {
    let mut eq = SemEquiv {
        old_ast,
        new_ast,
        r_fwd,
        type_memo,
        memo_gen,
        use_memo: true,
        active_fn: None,
        active_pairs: Vec::new(),
        hit_depth_cap: false,
        first_unmapped_referent: None,
    };
    eq.record_layout_stable(old_rec, new_rec, 0)
}

/// Returns the sorted `abi_tag` strings attached directly to declaration `d`
/// (O(1) fast path when the TU contains no `abi_tag` attributes).
pub(crate) fn decl_abi_tags<'a>(ast: &'a Ast, d: DeclId) -> Vec<&'a str> {
    if !ast.attrs.has_kind(AttrKind::ABI_TAG) {
        return Vec::new();
    }
    let mut tags: Vec<&'a str> = ast
        .lists
        .iter::<AttrId>(ast.attrs.of_decl(d))
        .filter_map(|aid| {
            let n = ast.attrs.get(aid);
            if n.kind != AttrKind::ABI_TAG || n.a == 0 {
                return None;
            }
            Some(ast.symbols().as_str(Symbol::from_index(n.a)))
        })
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// True if `d` is a compiler-predeclared non-TU implicit ABI record with no
/// source location (such as aarch64 `std::__va_list` underlying
/// `__builtin_va_list`), fixed by the verified target configuration.
///
/// Restricted to non-TU contexts (`redecl_context(ctx) != tu`) because
/// TU-scoped implicit builtins can enter `C` via Pass 2 and MUST therefore be
/// certified strictly through `R` (`same_entity_in_r`).
pub(crate) fn is_predeclared_abi_record(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    if n.kind() != DeclKind::CXXRecord || !n.has(DeclFlags::IMPLICIT) || n.loc().is_valid() {
        return false;
    }
    if n.ctx().is_none_or(|c| ast.redecl_context(c) == ast.tu) {
        return false;
    }
    n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s).starts_with("__"))
}

/// True iff `d` is a genuinely synthesized-only template specialization that
/// can NEVER enter the candidate relation `C` (neither `d` nor any
/// redeclaration in its entity group is an explicit specialization or explicit
/// instantiation, and `is_synthesized_decl(ast, d)` holds).
fn is_synthesized_only_spec(ast: &Ast, d: DeclId) -> bool {
    let Some((_, sp)) = ast.spec_info(d) else {
        return false;
    };
    if !matches!(sp.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation) {
        return false;
    }
    if !is_synthesized_decl(ast, d) {
        return false;
    }
    !ast.redecls_of(d).any(|r| {
        ast.spec_info(r).is_some_and(|(_, i)| {
            !matches!(i.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        }) || !is_synthesized_decl(ast, r)
    })
}

/// True iff `d` is a genuinely synthesized-only member of an implicit template
/// specialization that can NEVER enter `C`.
fn is_synthesized_only_member_spec(ast: &Ast, d: DeclId) -> bool {
    let Some((_, ms)) = ast.member_spec_info(d) else {
        return false;
    };
    matches!(ms.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
        && is_synthesized_decl(ast, d)
        && !ast.redecls_of(d).any(|r| !is_synthesized_decl(ast, r))
}

struct SemEquiv<'a> {
    old_ast: &'a Ast,
    new_ast: &'a Ast,
    r_fwd: &'a [u32],
    type_memo: &'a mut [TypeMemoSlot],
    memo_gen: u32,
    use_memo: bool,
    /// The function pair currently being compared, so references to its own
    /// `ParmVar`s inside trailing `requires`-clauses or `decltype(param)`
    /// match by parameter index.
    active_fn: Option<(DeclId, DeclId)>,
    /// Scoped local parameter pairs currently in scope (e.g. `requires (T x)`
    /// parameters inside a `RequiresExpr`).
    active_pairs: Vec<(DeclId, DeclId)>,
    /// Set if any recursive check hit [`MAX_DEPTH`] during the current call.
    hit_depth_cap: bool,
    /// First unmapped referent `DeclId` encountered when `same_entity` returns
    /// [`SigCheck::ReferentUnmapped`].
    first_unmapped_referent: Option<DeclId>,
}

macro_rules! seq_check {
    ($acc:expr, $next:expr) => {{
        let next = $next;
        $acc = $acc.combine(next);
        if $acc == SigCheck::SignatureChanged {
            return SigCheck::SignatureChanged;
        }
    }};
}

impl SemEquiv<'_> {
    fn same_abi_tags(&self, old_d: DeclId, new_d: DeclId) -> SigCheck {
        if !self.old_ast.attrs.has_kind(AttrKind::ABI_TAG)
            && !self.new_ast.attrs.has_kind(AttrKind::ABI_TAG)
        {
            return SigCheck::Equal;
        }
        SigCheck::from_bool(
            decl_abi_tags(self.old_ast, old_d) == decl_abi_tags(self.new_ast, new_d),
        )
    }

    #[allow(clippy::too_many_lines, reason = "exhaustive deny-by-default match over all DeclKinds")]
    fn decl_compatible(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let old_n = self.old_ast.decls.get(old_d);
        let new_n = self.new_ast.decls.get(new_d);
        if old_n.kind() != new_n.kind() {
            return SigCheck::SignatureChanged;
        }
        // `LinkageSpec` is transparent for semantic ownership (so macro-made
        // `__BEGIN_DECLS` wrappers do not cascade `OwnerUnmapped`), so we
        // certify effective language linkage directly in `I-sig`.
        if old_n.kind() != DeclKind::LinkageSpec
            && self.old_ast.in_extern_c_context(old_d) != self.new_ast.in_extern_c_context(new_d)
        {
            return SigCheck::SignatureChanged;
        }
        match old_n.kind() {
            // ---- TranslationUnit ----
            DeclKind::TranslationUnit => {
                SigCheck::from_bool(old_d == self.old_ast.tu && new_d == self.new_ast.tu)
            }

            // ---- Functions, methods, constructors, destructors, conversions, guides ----
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                let (Some(ofn), Some(nfn)) =
                    (self.old_ast.decls.function(old_d), self.new_ast.decls.function(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                if (ofn.spec.storage() == FnStorage::Static)
                    != (nfn.spec.storage() == FnStorage::Static)
                    || ofn.spec.constexpr_kind() != nfn.spec.constexpr_kind()
                    || ofn.spec.is_inline() != nfn.spec.is_inline()
                    || ofn.spec.is_virtual() != nfn.spec.is_virtual()
                    || ofn.spec.is_pure() != nfn.spec.is_pure()
                    || ofn.spec.is_deleted() != nfn.spec.is_deleted()
                    || ofn.spec.defaulted() != nfn.spec.defaulted()
                    || ofn.spec.is_explicit() != nfn.spec.is_explicit()
                {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_abi_tags(old_d, new_d);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                if old_n.kind() == DeclKind::CXXDeductionGuide {
                    match (
                        self.old_ast.names.view(old_n.name()),
                        self.new_ast.names.view(new_n.name()),
                    ) {
                        (DeclNameView::DeductionGuide(og), DeclNameView::DeductionGuide(ng)) => {
                            seq_check!(acc, self.same_entity(og, ng, depth + 1));
                        }
                        _ => return SigCheck::SignatureChanged,
                    }
                }
                if old_n.kind() == DeclKind::CXXConversion {
                    match (
                        self.old_ast.names.view(old_n.name()),
                        self.new_ast.names.view(new_n.name()),
                    ) {
                        (DeclNameView::Conversion(oc), DeclNameView::Conversion(nc)) => {
                            seq_check!(acc, self.same_type(oc, nc, depth + 1));
                        }
                        _ => return SigCheck::SignatureChanged,
                    }
                }
                let prev_fn = self.active_fn.replace((old_d, new_d));
                let r1 = self.same_type(ot, nt, depth + 1);
                acc = acc.combine(r1);
                if acc != SigCheck::SignatureChanged {
                    let r2 = self.same_opt_expr(
                        self.old_ast.templates.trailing_requires.get(old_d).copied(),
                        self.new_ast.templates.trailing_requires.get(new_d).copied(),
                        depth + 1,
                    );
                    acc = acc.combine(r2);
                }
                if acc != SigCheck::SignatureChanged {
                    let r3 = self.same_opt_spec_info(old_d, new_d, depth + 1);
                    acc = acc.combine(r3);
                }
                self.active_fn = prev_fn;
                acc
            }

            // ---- Primary templates ----
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => {
                let (Some(oti), Some(nti)) =
                    (self.old_ast.template_info(old_d), self.new_ast.template_info(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let (Some(opat), Some(npat)) = (oti.pattern, nti.pattern) else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_template_param_list(oti.params, nti.params, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.decl_compatible(opat, npat, depth + 1));
                acc
            }

            // ---- Concepts ----
            DeclKind::Concept => {
                let (Some(oti), Some(nti)) =
                    (self.old_ast.template_info(old_d), self.new_ast.template_info(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let (Some(oc), Some(nc)) = (oti.constraint, nti.constraint) else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_template_param_list(oti.params, nti.params, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr(oc, nc, depth + 1));
                acc
            }

            // ---- Partial specializations ----
            DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::VarTemplatePartialSpecialization => {
                let mut acc = self.same_partial_spec_info(old_d, new_d, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                if old_n.kind() == DeclKind::VarTemplatePartialSpecialization {
                    let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                        return SigCheck::SignatureChanged;
                    };
                    seq_check!(acc, self.same_type(ot, nt, depth + 1));
                }
                acc
            }

            // ---- Explicit / full specializations ----
            DeclKind::ClassTemplateSpecialization | DeclKind::VarTemplateSpecialization => {
                let mut acc = self.same_spec_info_required(old_d, new_d, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                if old_n.kind() == DeclKind::VarTemplateSpecialization {
                    let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                        return SigCheck::SignatureChanged;
                    };
                    seq_check!(acc, self.same_type(ot, nt, depth + 1));
                }
                acc
            }

            // ---- Template parameters ----
            DeclKind::TemplateTypeParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                if otp.depth != ntp.depth || otp.index != ntp.index || otp.pack != ntp.pack {
                    return SigCheck::SignatureChanged;
                }
                self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1)
            }
            DeclKind::NonTypeTemplateParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                if otp.depth != ntp.depth || otp.index != ntp.index || otp.pack != ntp.pack {
                    return SigCheck::SignatureChanged;
                }
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_type(ot, nt, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1));
                acc
            }
            DeclKind::TemplateTemplateParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                if otp.depth != ntp.depth
                    || otp.index != ntp.index
                    || otp.pack != ntp.pack
                    || otp.ttp_kind != ntp.ttp_kind
                {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_opt_template_param_list(otp.params, ntp.params, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1));
                acc
            }

            // ---- Using family and namespace aliases ----
            DeclKind::Using => {
                let (Some(oq), Some(nq)) =
                    (self.old_ast.using_qualifier(old_d), self.new_ast.using_qualifier(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_nns(oq, nq, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                let old_targets: Option<Vec<DeclId>> = self
                    .old_ast
                    .using_shadows(old_d)
                    .map(|os| self.old_ast.using_target(os))
                    .collect();
                let new_targets: Option<Vec<DeclId>> = self
                    .new_ast
                    .using_shadows(new_d)
                    .map(|ns| self.new_ast.using_target(ns))
                    .collect();
                let (Some(ot), Some(nt)) = (old_targets, new_targets) else {
                    return SigCheck::SignatureChanged;
                };
                seq_check!(acc, self.same_entity_set_bijection(&ot, &nt, depth + 1));
                acc
            }
            DeclKind::UsingEnum | DeclKind::UsingDirective => {
                let (Some(ot), Some(nt)) =
                    (self.old_ast.using_target(old_d), self.new_ast.using_target(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                self.same_entity(ot, nt, depth + 1)
            }
            DeclKind::NamespaceAlias => {
                if self.old_ast.using_target(old_d).is_none()
                    || self.new_ast.using_target(new_d).is_none()
                {
                    return SigCheck::SignatureChanged;
                }
                self.same_entity(
                    self.old_ast.resolve_alias(old_d),
                    self.new_ast.resolve_alias(new_d),
                    depth + 1,
                )
            }
            DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists => {
                let (Some(oq), Some(nq)) =
                    (self.old_ast.using_qualifier(old_d), self.new_ast.using_qualifier(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                self.same_nns(oq, nq, depth + 1)
            }
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                let (Some(ou), Some(nu)) =
                    (self.old_ast.shadow_using(old_d), self.new_ast.shadow_using(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let (Some(ot), Some(nt)) =
                    (self.old_ast.using_target(old_d), self.new_ast.using_target(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_entity(ou, nu, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_entity(ot, nt, depth + 1));
                acc
            }

            // ---- Typed value and alias declarations ----
            DeclKind::Var => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                if let (Some(ov), Some(nv)) =
                    (self.old_ast.decls.var(old_d), self.new_ast.decls.var(new_d))
                    && ((ov.spec.storage() == VarStorage::Static)
                        != (nv.spec.storage() == VarStorage::Static)
                        || ov.spec.tls() != nv.spec.tls()
                        || ov.spec.is_constexpr() != nv.spec.is_constexpr()
                        || ov.spec.is_constinit() != nv.spec.is_constinit()
                        || ov.spec.is_inline() != nv.spec.is_inline())
                {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_abi_tags(old_d, new_d);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                if self.old_ast.partial_spec_info(old_d).is_some()
                    || self.new_ast.partial_spec_info(new_d).is_some()
                {
                    seq_check!(acc, self.same_partial_spec_info(old_d, new_d, depth + 1));
                } else if self.old_ast.spec_info(old_d).is_some()
                    || self.new_ast.spec_info(new_d).is_some()
                {
                    seq_check!(acc, self.same_spec_info_required(old_d, new_d, depth + 1));
                }
                seq_check!(acc, self.same_type(ot, nt, depth + 1));
                acc
            }
            DeclKind::Field => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_type(ot, nt, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                if let (Some(of), Some(nf)) =
                    (self.old_ast.decls.field(old_d), self.new_ast.decls.field(new_d))
                {
                    if (of.flags & FieldData::MUTABLE) != (nf.flags & FieldData::MUTABLE) {
                        return SigCheck::SignatureChanged;
                    }
                    seq_check!(acc, self.same_opt_expr(of.bit_width, nf.bit_width, depth + 1));
                }
                acc
            }
            DeclKind::ParmVar => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                if let (Some(op), Some(np)) =
                    (self.old_ast.decls.param(old_d), self.new_ast.decls.param(new_d))
                {
                    let flag_mask = ParamData::PACK | ParamData::EXPLICIT_OBJECT;
                    if op.index != np.index || (op.flags & flag_mask) != (np.flags & flag_mask) {
                        return SigCheck::SignatureChanged;
                    }
                }
                self.same_type(ot, nt, depth + 1)
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let ot =
                    self.old_ast.decls.typedef(old_d).map(|t| t.underlying).or_else(|| old_n.ty());
                let nt =
                    self.new_ast.decls.typedef(new_d).map(|t| t.underlying).or_else(|| new_n.ty());
                let (Some(ot), Some(nt)) = (ot, nt) else {
                    return SigCheck::SignatureChanged;
                };
                self.same_type(ot, nt, depth + 1)
            }
            DeclKind::Binding | DeclKind::EnumConstant => {
                // Tier 3: enumerator values are definition content (their
                // effects on signatures such as array bounds are caught via
                // those signatures' canonical types).
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return SigCheck::SignatureChanged;
                };
                self.same_type(ot, nt, depth + 1)
            }

            // ---- Primary tags & structural scopes ----
            DeclKind::CXXRecord => {
                let ol = self.old_ast.closure_lambda(old_d);
                let nl = self.new_ast.closure_lambda(new_d);
                match (ol, nl) {
                    (Some(ol_id), Some(nl_id)) => {
                        // Itanium ABI closure numbering (`lambda_mangle`): a
                        // closure whose per-context mangling number changed
                        // (e.g. after reordering in-class/template-default
                        // lambdas) does NOT have the same ABI identity.
                        let old_m = self.old_ast.exprs.lambdas.get(ol_id).mangling;
                        let new_m = self.new_ast.exprs.lambdas.get(nl_id).mangling;
                        if old_m.number != new_m.number {
                            return SigCheck::SignatureChanged;
                        }
                        return match (old_m.context, new_m.context) {
                            (None, None) => SigCheck::Equal,
                            (Some(oc), Some(nc)) => self.same_entity(oc, nc, depth + 1),
                            (Some(_), None) | (None, Some(_)) => SigCheck::SignatureChanged,
                        };
                    }
                    (Some(_), None) | (None, Some(_)) => return SigCheck::SignatureChanged,
                    (None, None) => {}
                }
                if self.old_ast.partial_spec_info(old_d).is_some()
                    || self.new_ast.partial_spec_info(new_d).is_some()
                {
                    return self.same_partial_spec_info(old_d, new_d, depth + 1);
                }
                if self.old_ast.spec_info(old_d).is_some()
                    || self.new_ast.spec_info(new_d).is_some()
                {
                    return self.same_spec_info_required(old_d, new_d, depth + 1);
                }
                if old_n.name().is_empty() != new_n.name().is_empty() {
                    return SigCheck::SignatureChanged;
                }
                if self.old_ast.described_template(old_d).is_some()
                    != self.new_ast.described_template(new_d).is_some()
                {
                    return SigCheck::SignatureChanged;
                }
                let (Some(or), Some(nr)) =
                    (self.old_ast.decls.record(old_d), self.new_ast.decls.record(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                if or.tag != nr.tag {
                    return SigCheck::SignatureChanged;
                }
                self.same_abi_tags(old_d, new_d)
            }
            DeclKind::Enum => {
                if old_n.name().is_empty() != new_n.name().is_empty() {
                    return SigCheck::SignatureChanged;
                }
                let (Some(oe), Some(ne)) =
                    (self.old_ast.decls.enumeration(old_d), self.new_ast.decls.enumeration(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let mask = EnumData::SCOPED | EnumData::FIXED;
                if (oe.flags & mask) != (ne.flags & mask) {
                    return SigCheck::SignatureChanged;
                }
                if (oe.flags & EnumData::FIXED) != 0 {
                    self.same_opt_type(oe.int_type, ne.int_type, depth + 1)
                } else {
                    SigCheck::Equal
                }
            }
            DeclKind::Namespace => {
                if old_n.name().is_empty() != new_n.name().is_empty() {
                    return SigCheck::SignatureChanged;
                }
                let (Some(ons), Some(nns)) =
                    (self.old_ast.decls.namespace(old_d), self.new_ast.decls.namespace(new_d))
                else {
                    return SigCheck::SignatureChanged;
                };
                let mask = NamespaceData::INLINE | NamespaceData::ANONYMOUS;
                if (ons.flags & mask) != (nns.flags & mask) {
                    return SigCheck::SignatureChanged;
                }
                self.same_abi_tags(old_d, new_d)
            }
            DeclKind::LinkageSpec => SigCheck::from_bool(
                self.old_ast.decls.scope(old_d).map(|s| s.aux)
                    == self.new_ast.decls.scope(new_d).map(|s| s.aux),
            ),
            DeclKind::Export | DeclKind::Empty => SigCheck::Equal,
            DeclKind::AccessSpec => {
                SigCheck::from_bool(old_n.misc().access() == new_n.misc().access())
            }
            DeclKind::StaticAssert => {
                let (Some(osa), Some(nsa)) = (
                    self.old_ast.decls.static_assert(old_d),
                    self.new_ast.decls.static_assert(new_d),
                ) else {
                    return SigCheck::SignatureChanged;
                };
                self.same_expr(osa.cond, nsa.cond, depth + 1)
            }
            DeclKind::Friend => match (
                self.old_ast.decls.friend_target(old_d),
                self.new_ast.decls.friend_target(new_d),
            ) {
                (FriendTarget::Decl(od), FriendTarget::Decl(nd)) => {
                    self.same_entity(od, nd, depth + 1)
                }
                (FriendTarget::Type { ty: ot, .. }, FriendTarget::Type { ty: nt, .. }) => {
                    self.same_type(ot, nt, depth + 1)
                }
                _ => SigCheck::SignatureChanged,
            },
            DeclKind::BuiltinTemplate | DeclKind::Label => {
                self.same_decl_name(Some(old_n.name()), Some(new_n.name()), depth + 1)
            }
            DeclKind::FileScopeAsm => self.same_opt_expr(
                self.old_ast.file_scope_asm_string(old_d),
                self.new_ast.file_scope_asm_string(new_d),
                depth + 1,
            ),
            DeclKind::IndirectField => {
                let oc = self.old_ast.lists.get(self.old_ast.indirect_field_chain(old_d));
                let nc = self.new_ast.lists.get(self.new_ast.indirect_field_chain(new_d));
                if oc.len() != nc.len() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = SigCheck::Equal;
                for (&a, &b) in oc.iter().zip(nc) {
                    seq_check!(acc, self.same_entity(DeclId::new(a), DeclId::new(b), depth + 1));
                }
                acc
            }
            DeclKind::ImplicitParam => self.same_opt_type(old_n.ty(), new_n.ty(), depth + 1),

            // ---- Uncertifiable / strictly denied by default ----
            DeclKind::UsingPack
            | DeclKind::FriendTemplate
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::ContractResultName
            | DeclKind::ConstevalBlock => SigCheck::ReferentUnmapped,
        }
    }

    fn same_entity_set_bijection(
        &mut self,
        old_targets: &[DeclId],
        new_targets: &[DeclId],
        depth: u32,
    ) -> SigCheck {
        if old_targets.len() != new_targets.len() {
            return SigCheck::SignatureChanged;
        }
        let mut used = vec![false; new_targets.len()];
        let mut acc = SigCheck::Equal;
        for &ot in old_targets {
            let mut matched = false;
            let mut saw_unmapped = false;
            for (j, &nt) in new_targets.iter().enumerate() {
                if used[j] {
                    continue;
                }
                match self.same_entity(ot, nt, depth + 1) {
                    SigCheck::Equal => {
                        used[j] = true;
                        matched = true;
                        break;
                    }
                    SigCheck::ReferentUnmapped => {
                        saw_unmapped = true;
                    }
                    SigCheck::SignatureChanged => {}
                }
            }
            if !matched {
                if saw_unmapped {
                    acc = acc.combine(SigCheck::ReferentUnmapped);
                } else {
                    return SigCheck::SignatureChanged;
                }
            }
        }
        acc
    }

    fn same_partial_spec_info(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> SigCheck {
        let (Some((_, ops)), Some((_, nps))) =
            (self.old_ast.partial_spec_info(old_d), self.new_ast.partial_spec_info(new_d))
        else {
            return SigCheck::SignatureChanged;
        };
        let mut acc = self.same_entity(ops.template, nps.template, depth + 1);
        if acc == SigCheck::SignatureChanged {
            return SigCheck::SignatureChanged;
        }
        seq_check!(acc, self.same_template_param_list(ops.params, nps.params, depth + 1));
        seq_check!(acc, self.same_arg_list(ops.canonical, nps.canonical, depth + 1));
        acc
    }

    fn same_spec_info_required(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> SigCheck {
        let (Some((_, osp)), Some((_, nsp))) =
            (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d))
        else {
            return SigCheck::SignatureChanged;
        };
        if osp.kind != nsp.kind {
            return SigCheck::SignatureChanged;
        }
        let mut acc = self.same_entity(osp.template, nsp.template, depth + 1);
        if acc == SigCheck::SignatureChanged {
            return SigCheck::SignatureChanged;
        }
        seq_check!(acc, self.same_arg_list(osp.args, nsp.args, depth + 1));
        acc
    }

    fn same_opt_spec_info(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> SigCheck {
        match (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d)) {
            (None, None) => SigCheck::Equal,
            (Some(_), Some(_)) => self.same_spec_info_required(old_d, new_d, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    #[inline]
    fn r_get(&self, d: DeclId) -> Option<DeclId> {
        let raw = self.r_fwd.get(d.index() as usize).copied().unwrap_or(0);
        DeclId::from_raw(raw)
    }

    /// Strictly existential entity-group check against `R`:
    /// - `Some(true)` iff **some** mapped redeclaration in `old_d`'s group
    ///   maps into `new_d`'s redeclaration group (monotone in `R`: shrinking
    ///   `R` can never turn `false`/`None` into `true`!).
    /// - `Some(false)` iff at least one redeclaration in `old_d`'s group is
    ///   mapped in `R`, and none lands in `new_d`'s group.
    /// - `None` iff no redeclaration in `old_d`'s group is mapped in `R`.
    ///
    /// Redeclaration-group splits/merges are left exclusively to the outer
    /// stratified `I-entity` pass so the inner `I-sig` fixed point is strictly
    /// monotone and sweep-order independent.
    fn same_entity_in_r(&self, old_d: DeclId, new_d: DeclId) -> Option<bool> {
        let old_first = self.old_ast.first(old_d);
        let new_first = self.new_ast.first(new_d);
        let mut any_mapped = false;
        for r in self.old_ast.redecls_of(old_first) {
            if let Some(mapped) = self.r_get(r) {
                any_mapped = true;
                if self.new_ast.first(mapped) == new_first {
                    return Some(true);
                }
            }
        }
        if let Some(mapped) = self.r_get(old_d) {
            any_mapped = true;
            if self.new_ast.first(mapped) == new_first {
                return Some(true);
            }
        }
        if any_mapped { Some(false) } else { None }
    }

    /// Compares referenced entity `old_d` (in `P`) with `new_d` (in `P'`)
    /// against the dense correspondence `R`.
    #[allow(clippy::too_many_lines)]
    fn same_entity(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let ok = self.old_ast.decls.get(old_d).kind();
        let nk = self.new_ast.decls.get(new_d).kind();
        if ok != nk {
            return SigCheck::SignatureChanged;
        }

        // Template parameters referenced inside types or constraint expressions
        // compare by canonical position `(kind, depth, index, pack, ttp_kind)`
        // without re-entering `tp.constraint`, avoiding cycles such as
        // `template<C auto N>` whose constraint is `C<decltype(N)>`.
        if matches!(
            ok,
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) {
            let (Some(otp), Some(ntp)) =
                (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
            else {
                return SigCheck::SignatureChanged;
            };
            return SigCheck::from_bool(
                otp.depth == ntp.depth
                    && otp.index == ntp.index
                    && otp.pack == ntp.pack
                    && otp.ttp_kind == ntp.ttp_kind,
            );
        }

        // Scoped parameter pairs (e.g. `RequiresExpr` parameters).
        if self.active_pairs.iter().rev().any(|&(oa, na)| oa == old_d && na == new_d) {
            return SigCheck::Equal;
        }

        // Function parameters of the active function compare by position and type.
        if ok == DeclKind::ParmVar
            && let Some((ofn, nfn)) = self.active_fn
            && let (Some(ofd), Some(nfd)) =
                (self.old_ast.decls.function(ofn), self.new_ast.decls.function(nfn))
        {
            let ops = self.old_ast.lists.get(ofd.params);
            let nps = self.new_ast.lists.get(nfd.params);
            if let (Some(oi), Some(ni)) = (
                ops.iter().position(|&raw| DeclId::new(raw) == old_d),
                nps.iter().position(|&raw| DeclId::new(raw) == new_d),
            ) {
                if oi != ni {
                    return SigCheck::SignatureChanged;
                }
                return self.same_opt_type(
                    self.old_ast.decls.get(old_d).ty(),
                    self.new_ast.decls.get(new_d).ty(),
                    depth + 1,
                );
            }
        }

        // Primary check: strictly existential entity identity via `R`.
        if let Some(matched) = self.same_entity_in_r(old_d, new_d) {
            return SigCheck::from_bool(matched);
        }

        // `same_entity_in_r == None` is FINAL (`ReferentUnmapped`) for every
        // declaration that CAN be a candidate in `C` (including user-written
        // declarations, template patterns, explicit specializations/instantiations,
        // and TU-scoped Pass-2 builtins).
        //
        // The structural fallbacks below trigger ONLY for genuinely
        // synthesized-only / never-in-`C` declarations:
        //   1. Non-TU predeclared ABI records (e.g. aarch64 `std::__va_list`) —
        //      fixed constants determined solely by the verified target config.
        //   2. Implicit/undeclared template specializations (no explicit
        //      redeclaration anywhere in `redecls_of`, and `is_synthesized_decl`).
        //   3. Members of implicit template specializations (`is_synthesized_decl`).
        //
        // Monotonicity in `R`: because no declaration entering these fallbacks
        // can ever appear in `C` (or `R`), shrinking `R` can never cause a
        // previously `Some(false)` check to newly enter a fallback; and every
        // recursive check inside (2) and (3) queries `R` only positively via
        // `same_entity` / `same_arg_list`. Hence `same_entity` is strictly
        // monotone in `R`.

        // 1. Compiler-predeclared non-TU implicit ABI record (e.g. `std::__va_list`).
        if is_predeclared_abi_record(self.old_ast, old_d)
            && is_predeclared_abi_record(self.new_ast, new_d)
        {
            let mut acc = self.same_decl_name(
                Some(self.old_ast.decls.get(old_d).name()),
                Some(self.new_ast.decls.get(new_d).name()),
                depth + 1,
            );
            if acc == SigCheck::SignatureChanged {
                return SigCheck::SignatureChanged;
            }
            let ctx_check =
                match (self.old_ast.decls.get(old_d).ctx(), self.new_ast.decls.get(new_d).ctx()) {
                    (Some(oc), Some(nc)) => {
                        let on = self.old_ast.decls.get(oc);
                        let nn = self.new_ast.decls.get(nc);
                        if on.kind() == nn.kind() {
                            self.same_decl_name(Some(on.name()), Some(nn.name()), depth + 1)
                        } else {
                            SigCheck::SignatureChanged
                        }
                    }
                    (None, None) => SigCheck::Equal,
                    (Some(_), None) | (None, Some(_)) => SigCheck::SignatureChanged,
                };
            seq_check!(acc, ctx_check);
            return acc;
        }

        // 2. Synthesized-only implicit/undeclared template specialization:
        //    compare by primary template entity + canonical template arguments.
        if let (Some((_, osp)), Some((_, nsp))) =
            (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d))
        {
            let o_synth = is_synthesized_only_spec(self.old_ast, old_d);
            let n_synth = is_synthesized_only_spec(self.new_ast, new_d);
            if o_synth && n_synth {
                let mut acc = self.same_entity(osp.template, nsp.template, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_arg_list(osp.args, nsp.args, depth + 1));
                return acc;
            }
            if o_synth != n_synth {
                return SigCheck::SignatureChanged;
            }
            if self.first_unmapped_referent.is_none() {
                self.first_unmapped_referent = Some(old_d);
            }
            return SigCheck::ReferentUnmapped;
        }

        // 3. Synthesized-only member of an implicit template specialization:
        //    compare by enclosing specialization + pattern member.
        if let (Some((_, oms)), Some((_, nms))) =
            (self.old_ast.member_spec_info(old_d), self.new_ast.member_spec_info(new_d))
            && let (Some(oc), Some(nc)) =
                (self.old_ast.decls.get(old_d).ctx(), self.new_ast.decls.get(new_d).ctx())
        {
            let o_synth = is_synthesized_only_member_spec(self.old_ast, old_d);
            let n_synth = is_synthesized_only_member_spec(self.new_ast, new_d);
            if o_synth && n_synth {
                let mut acc = self.same_entity(oc, nc, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_entity(oms.instantiated_from, nms.instantiated_from, depth + 1)
                );
                return acc;
            }
            if o_synth != n_synth {
                return SigCheck::SignatureChanged;
            }
            if self.first_unmapped_referent.is_none() {
                self.first_unmapped_referent = Some(old_d);
            }
            return SigCheck::ReferentUnmapped;
        }

        // Referenced entity in `P` has no correspondence in `R`: refuse!
        if self.first_unmapped_referent.is_none() {
            self.first_unmapped_referent = Some(old_d);
        }
        SigCheck::ReferentUnmapped
    }

    fn same_opt_template_param_list(
        &mut self,
        old_l: Option<TemplateParamListId>,
        new_l: Option<TemplateParamListId>,
        depth: u32,
    ) -> SigCheck {
        match (old_l, new_l) {
            (None, None) => SigCheck::Equal,
            (Some(ol), Some(nl)) => self.same_template_param_list(ol, nl, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    fn same_template_param_list(
        &mut self,
        old_l: TemplateParamListId,
        new_l: TemplateParamListId,
        depth: u32,
    ) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let ol = *self.old_ast.templates.param_list(old_l);
        let nl = *self.new_ast.templates.param_list(new_l);
        let op = self.old_ast.lists.get(ol.params);
        let np = self.new_ast.lists.get(nl.params);
        if op.len() != np.len() {
            return SigCheck::SignatureChanged;
        }
        let mut acc = SigCheck::Equal;
        for (&raw_o, &raw_n) in op.iter().zip(np) {
            seq_check!(
                acc,
                self.decl_compatible(DeclId::new(raw_o), DeclId::new(raw_n), depth + 1)
            );
        }
        seq_check!(acc, self.same_opt_expr(ol.requires, nl.requires, depth + 1));
        acc
    }

    fn same_opt_type(
        &mut self,
        old_t: Option<QualType>,
        new_t: Option<QualType>,
        depth: u32,
    ) -> SigCheck {
        match (old_t, new_t) {
            (None, None) => SigCheck::Equal,
            (Some(ot), Some(nt)) => self.same_type(ot, nt, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    /// Peels transparent sugar (`Typedef`, `Using`, `Elaborated`, `Paren`,
    /// `Decayed`, `Attributed`, `SubstTemplateTypeParm`, alias templates,
    /// `QualifiedArray`, non-dependent `Decltype`/`TypeOf`/`UnaryTransform`/
    /// `Auto`/`Splice`) while stopping at nodes whose written expressions or
    /// sugared children must be inspected (`Decltype` of a `DependentDecltype`,
    /// `Function`, `DependentSizedArray`, `TemplateSpecialization`, etc.).
    fn peel_to_written(ast: &Ast, mut q: QualType) -> QualType {
        for _ in 0..64 {
            match ast.types.view(q.ty()) {
                // Unwrap `QualifiedArray` without canonicalizing its element
                // (`desugar_once` calls `canonical(q)` which would erase nested
                // `Decltype` sugar). Canonical qualifiers are checked on the
                // canonical pair alongside this sugared walk.
                TypeView::QualifiedArray { base, .. } => {
                    q = QualType::unqual(base);
                }
                // For a non-alias `TemplateSpecialization` with a non-canonical
                // `underlying` (e.g. converted/defaulted dependent args keeping
                // sugared `Decltype`), step into `underlying`; if `underlying`
                // is already a canonical `TemplateSpecialization`, stop here to
                // keep the written sugared arguments.
                TypeView::TemplateSpecialization { underlying: Some(u), alias: false, .. }
                    if ast.types.kind(u.ty()) == TypeKind::TemplateSpecialization =>
                {
                    if ast.types.is_canonical(u.ty()) {
                        break;
                    }
                    q = u;
                }
                _ => {
                    let next = ast.types.desugar_once(q);
                    if next.ty() == q.ty() {
                        break;
                    }
                    q = next;
                }
            }
        }
        q
    }

    /// Extracts the written `Decltype` expression from `sugared` when present,
    /// falling back to `profile_expr(profile)` when no sugared `Decltype`
    /// wrapper is available.
    fn dependent_decltype_expr(
        ast: &Ast,
        sugared: Option<TypeId>,
        profile: ProfileId,
    ) -> Option<ExprId> {
        if let Some(t) = sugared
            && let TypeView::Decltype { expr, .. } = ast.types.view(t)
        {
            return Some(expr);
        }
        ast.types.profile_expr(profile)
    }

    /// Peels sugar wrappers on a `TemplateNameId` (`Qualified`, `Using`,
    /// `SubstTemplateTemplateParm`) while keeping written dependent `Nns` and
    /// `Splice` expressions intact.
    fn peel_template_name(ast: &Ast, mut n: TemplateNameId) -> TemplateNameId {
        for _ in 0..32 {
            match ast.types.template_name_view(n) {
                TemplateName::Qualified { underlying, .. }
                | TemplateName::Using { underlying, .. }
                | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
                    if underlying == n {
                        break;
                    }
                    n = underlying;
                }
                _ => break,
            }
        }
        n
    }

    fn same_type(&mut self, old_t: QualType, new_t: QualType, depth: u32) -> SigCheck {
        self.same_type_with_sugar(old_t, new_t, Some(old_t), Some(new_t), depth)
    }

    fn same_type_with_sugar(
        &mut self,
        old_c: QualType,
        new_c: QualType,
        old_s: Option<QualType>,
        new_s: Option<QualType>,
        depth: u32,
    ) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let oc = self.old_ast.types.canonical(old_c);
        let nc = self.new_ast.types.canonical(new_c);
        if oc.quals() != nc.quals() {
            return SigCheck::SignatureChanged;
        }

        // Dependent / instantiation-dependent canonical types can share a
        // `[temp.over.link]` `ProfileId` across distinct written expressions
        // with different definition-time found sets (`dependent_member_found`),
        // including when nested inside pointers, references, arrays, template
        // arguments, function types, etc. Bypass `type_memo` (keyed on the
        // shared canonical id) and walk the sugared types alongside the
        // canonical pair so every reached dependent expression is compared as
        // written.
        let dep = self.old_ast.types.flags(oc.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            || self.new_ast.types.flags(nc.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION);

        let memo_idx = oc.ty().raw() as usize;
        let can_memo = !dep
            && self.use_memo
            && depth <= MEMO_MAX_DEPTH
            && self.active_fn.is_none()
            && self.active_pairs.is_empty()
            && memo_idx < self.type_memo.len();
        if can_memo {
            let slot = self.type_memo[memo_idx];
            if slot.epoch == self.memo_gen
                && slot.new_ty == nc.ty().raw()
                && let Some(cached) = SigCheck::from_u8(slot.verdict)
            {
                return cached;
            }
        }

        let (os, ns) = if dep {
            (
                old_s
                    .filter(|s| s.ty() != oc.ty())
                    .map(|s| Self::peel_to_written(self.old_ast, s).ty()),
                new_s
                    .filter(|s| s.ty() != nc.ty())
                    .map(|s| Self::peel_to_written(self.new_ast, s).ty()),
            )
        } else {
            (None, None)
        };

        let saved_cap = self.hit_depth_cap;
        self.hit_depth_cap = false;

        let res = self.same_canon_type_inner(oc.ty(), nc.ty(), os, ns, depth);

        let sub_hit_cap = self.hit_depth_cap;
        self.hit_depth_cap = saved_cap || sub_hit_cap;

        if can_memo && !sub_hit_cap {
            self.type_memo[memo_idx] =
                TypeMemoSlot { epoch: self.memo_gen, new_ty: nc.ty().raw(), verdict: res.to_u8() };
        }
        res
    }

    #[allow(clippy::too_many_lines, reason = "exhaustive canonical TypeView comparator")]
    fn same_canon_type_inner(
        &mut self,
        oc: TypeId,
        nc: TypeId,
        os: Option<TypeId>,
        ns: Option<TypeId>,
        depth: u32,
    ) -> SigCheck {
        let ov = os.map(|t| self.old_ast.types.view(t));
        let nv = ns.map(|t| self.new_ast.types.view(t));
        match (self.old_ast.types.view(oc), self.new_ast.types.view(nc)) {
            (TypeView::Builtin(a), TypeView::Builtin(b)) => SigCheck::from_bool(a == b),
            (
                TypeView::BitInt { signed: sa, width: wa, .. },
                TypeView::BitInt { signed: sb, width: wb, .. },
            ) => SigCheck::from_bool(sa == sb && wa == wb),
            (
                TypeView::DependentBitInt { signed: sa, width: wa },
                TypeView::DependentBitInt { signed: sb, width: wb },
            ) => {
                if sa != sb {
                    return SigCheck::SignatureChanged;
                }
                let swa = match ov {
                    Some(TypeView::DependentBitInt { width, .. }) => width,
                    _ => wa,
                };
                let swb = match nv {
                    Some(TypeView::DependentBitInt { width, .. }) => width,
                    _ => wb,
                };
                self.same_expr_operand(swa, swb, depth + 1)
            }
            (TypeView::Pointer(a), TypeView::Pointer(b)) => {
                let sa = match ov {
                    Some(TypeView::Pointer(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::Pointer(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::LValueRef(a), TypeView::LValueRef(b)) => {
                let sa = match ov {
                    Some(TypeView::LValueRef(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::LValueRef(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::RValueRef(a), TypeView::RValueRef(b)) => {
                let sa = match ov {
                    Some(TypeView::RValueRef(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::RValueRef(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::IncompleteArray(a), TypeView::IncompleteArray(b)) => {
                let sa = match ov {
                    Some(TypeView::IncompleteArray(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::IncompleteArray(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::Complex(a), TypeView::Complex(b)) => {
                let sa = match ov {
                    Some(TypeView::Complex(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::Complex(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::Atomic(a), TypeView::Atomic(b)) => {
                let sa = match ov {
                    Some(TypeView::Atomic(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::Atomic(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (TypeView::Paren(a), TypeView::Paren(b)) => {
                let sa = match ov {
                    Some(TypeView::Paren(x)) => Some(x),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::Paren(x)) => Some(x),
                    _ => None,
                };
                self.same_type_with_sugar(a, b, sa, sb, depth + 1)
            }
            (
                TypeView::MemberPointer { pointee: pa, class: ca },
                TypeView::MemberPointer { pointee: pb, class: cb },
            ) => {
                let (spa, sca) = match ov {
                    Some(TypeView::MemberPointer { pointee, class }) => {
                        (Some(pointee), Some(QualType::unqual(class)))
                    }
                    _ => (None, None),
                };
                let (spb, scb) = match nv {
                    Some(TypeView::MemberPointer { pointee, class }) => {
                        (Some(pointee), Some(QualType::unqual(class)))
                    }
                    _ => (None, None),
                };
                let mut acc = self.same_type_with_sugar(pa, pb, spa, spb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_type_with_sugar(
                        QualType::unqual(ca),
                        QualType::unqual(cb),
                        sca,
                        scb,
                        depth + 1,
                    )
                );
                acc
            }
            (TypeView::ConstantArray(a), TypeView::ConstantArray(b)) => {
                if a.size != b.size {
                    return SigCheck::SignatureChanged;
                }
                let sa = match ov {
                    Some(TypeView::ConstantArray(x)) => Some(x.elem),
                    _ => None,
                };
                let sb = match nv {
                    Some(TypeView::ConstantArray(x)) => Some(x.elem),
                    _ => None,
                };
                self.same_type_with_sugar(a.elem, b.elem, sa, sb, depth + 1)
            }
            (
                TypeView::VariableArray { elem: ea, size: sa },
                TypeView::VariableArray { elem: eb, size: sb },
            ) => {
                let sea = match ov {
                    Some(TypeView::VariableArray { elem, .. }) => Some(elem),
                    _ => None,
                };
                let seb = match nv {
                    Some(TypeView::VariableArray { elem, .. }) => Some(elem),
                    _ => None,
                };
                let mut acc = self.same_type_with_sugar(ea, eb, sea, seb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr(sa, sb, depth + 1));
                acc
            }
            (
                TypeView::DependentSizedArray { elem: ea, size: sa },
                TypeView::DependentSizedArray { elem: eb, size: sb },
            ) => {
                let (sea, ssa) = match ov {
                    Some(TypeView::DependentSizedArray { elem, size }) => (Some(elem), size),
                    _ => (None, sa),
                };
                let (seb, ssb) = match nv {
                    Some(TypeView::DependentSizedArray { elem, size }) => (Some(elem), size),
                    _ => (None, sb),
                };
                let mut acc = self.same_type_with_sugar(ea, eb, sea, seb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr_operand(ssa, ssb, depth + 1));
                acc
            }
            (TypeView::Function(fa), TypeView::Function(fb)) => {
                let sfa = match ov {
                    Some(TypeView::Function(f)) => Some(f),
                    _ => None,
                };
                let sfb = match nv {
                    Some(TypeView::Function(f)) => Some(f),
                    _ => None,
                };
                self.same_function_proto(&fa, &fb, sfa.as_ref(), sfb.as_ref(), depth)
            }
            (TypeView::Record(a), TypeView::Record(b))
            | (TypeView::Enum(a), TypeView::Enum(b))
            | (TypeView::UnresolvedUsing(a), TypeView::UnresolvedUsing(b))
            | (TypeView::TemplateTypeParm(a), TypeView::TemplateTypeParm(b)) => {
                self.same_entity(a, b, depth + 1)
            }
            (
                TypeView::Vector { elem: ea, count: ca, kind: ka, .. },
                TypeView::Vector { elem: eb, count: cb, kind: kb, .. },
            ) => {
                if ca != cb || ka != kb {
                    return SigCheck::SignatureChanged;
                }
                let sea = match ov {
                    Some(TypeView::Vector { elem, .. }) => Some(elem),
                    _ => None,
                };
                let seb = match nv {
                    Some(TypeView::Vector { elem, .. }) => Some(elem),
                    _ => None,
                };
                self.same_type_with_sugar(ea, eb, sea, seb, depth + 1)
            }
            (
                TypeView::DependentVector { elem: ea, size: sa, kind: ka },
                TypeView::DependentVector { elem: eb, size: sb, kind: kb },
            ) => {
                if ka != kb {
                    return SigCheck::SignatureChanged;
                }
                let (sea, ssa) = match ov {
                    Some(TypeView::DependentVector { elem, size, .. }) => (Some(elem), size),
                    _ => (None, sa),
                };
                let (seb, ssb) = match nv {
                    Some(TypeView::DependentVector { elem, size, .. }) => (Some(elem), size),
                    _ => (None, sb),
                };
                let mut acc = self.same_type_with_sugar(ea, eb, sea, seb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr_operand(ssa, ssb, depth + 1));
                acc
            }
            (
                TypeView::ExtQual { base: ba, word: wa },
                TypeView::ExtQual { base: bb, word: wb },
            ) => {
                if wa != wb {
                    return SigCheck::SignatureChanged;
                }
                let sba = match ov {
                    Some(TypeView::ExtQual { base, .. }) => Some(base),
                    _ => None,
                };
                let sbb = match nv {
                    Some(TypeView::ExtQual { base, .. }) => Some(base),
                    _ => None,
                };
                self.same_type_with_sugar(ba, bb, sba, sbb, depth + 1)
            }
            (
                TypeView::DependentAddrSpace { pointee: pa, space: sa },
                TypeView::DependentAddrSpace { pointee: pb, space: sb },
            ) => {
                let (spa, ssa) = match ov {
                    Some(TypeView::DependentAddrSpace { pointee, space }) => (Some(pointee), space),
                    _ => (None, sa),
                };
                let (spb, ssb) = match nv {
                    Some(TypeView::DependentAddrSpace { pointee, space }) => (Some(pointee), space),
                    _ => (None, sb),
                };
                let mut acc = self.same_type_with_sugar(pa, pb, spa, spb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr_operand(ssa, ssb, depth + 1));
                acc
            }
            (
                TypeView::QualifiedArray { quals: qa, base: ba },
                TypeView::QualifiedArray { quals: qb, base: bb },
            ) => {
                if qa != qb {
                    return SigCheck::SignatureChanged;
                }
                let sba = match ov {
                    Some(TypeView::QualifiedArray { base, .. }) => Some(QualType::unqual(base)),
                    _ => None,
                };
                let sbb = match nv {
                    Some(TypeView::QualifiedArray { base, .. }) => Some(QualType::unqual(base)),
                    _ => None,
                };
                self.same_type_with_sugar(
                    QualType::unqual(ba),
                    QualType::unqual(bb),
                    sba,
                    sbb,
                    depth + 1,
                )
            }
            (
                TypeView::CanonTemplateTypeParm { depth: da, index: ia, pack: pa },
                TypeView::CanonTemplateTypeParm { depth: db, index: ib, pack: pb },
            ) => SigCheck::from_bool(da == db && ia == ib && pa == pb),
            (
                TypeView::SubstTemplateTypeParmPack { index: ia, pack: pa, .. },
                TypeView::SubstTemplateTypeParmPack { index: ib, pack: pb, .. },
            ) => {
                if ia != ib {
                    return SigCheck::SignatureChanged;
                }
                let spa = match ov {
                    Some(TypeView::SubstTemplateTypeParmPack { pack, .. }) => Some(pack),
                    _ => None,
                };
                let spb = match nv {
                    Some(TypeView::SubstTemplateTypeParmPack { pack, .. }) => Some(pack),
                    _ => None,
                };
                self.same_arg_list_with_sugar(pa, pb, spa, spb, depth + 1)
            }
            (
                TypeView::TemplateSpecialization { name: na, args: aa, .. },
                TypeView::TemplateSpecialization { name: nb, args: ab, .. },
            ) => {
                let (sna, saa) = match ov {
                    Some(TypeView::TemplateSpecialization { name, args, .. }) => (name, Some(args)),
                    _ => (na, None),
                };
                let (snb, sab) = match nv {
                    Some(TypeView::TemplateSpecialization { name, args, .. }) => (name, Some(args)),
                    _ => (nb, None),
                };
                let mut acc = self.same_template_name(sna, snb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_arg_list_with_sugar(
                        self.old_ast.types.canonical_args(aa),
                        self.new_ast.types.canonical_args(ab),
                        saa,
                        sab,
                        depth + 1,
                    )
                );
                acc
            }
            (
                TypeView::InjectedClassName { pattern: pa, injected: ia },
                TypeView::InjectedClassName { pattern: pb, injected: ib },
            ) => {
                let mut acc = self.same_entity(pa, pb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                let sia = match ov {
                    Some(TypeView::InjectedClassName { injected, .. }) => Some(injected),
                    _ => None,
                };
                let sib = match nv {
                    Some(TypeView::InjectedClassName { injected, .. }) => Some(injected),
                    _ => None,
                };
                seq_check!(acc, self.same_type_with_sugar(ia, ib, sia, sib, depth + 1));
                acc
            }
            (
                TypeView::DependentName { nns: na, name: sa, .. },
                TypeView::DependentName { nns: nb, name: sb, .. },
            ) => {
                if self.old_ast.symbols().as_str(sa) != self.new_ast.symbols().as_str(sb) {
                    return SigCheck::SignatureChanged;
                }
                let sna = match ov {
                    Some(TypeView::DependentName { nns, .. }) => nns,
                    _ => na,
                };
                let snb = match nv {
                    Some(TypeView::DependentName { nns, .. }) => nns,
                    _ => nb,
                };
                self.same_nns(sna, snb, depth + 1)
            }
            (
                TypeView::DependentTemplateSpecialization { nns: na, name: sa, args: aa, .. },
                TypeView::DependentTemplateSpecialization { nns: nb, name: sb, args: ab, .. },
            ) => {
                if self.old_ast.symbols().as_str(sa) != self.new_ast.symbols().as_str(sb) {
                    return SigCheck::SignatureChanged;
                }
                let (sna, saa) = match ov {
                    Some(TypeView::DependentTemplateSpecialization { nns, args, .. }) => {
                        (nns, Some(args))
                    }
                    _ => (na, None),
                };
                let (snb, sab) = match nv {
                    Some(TypeView::DependentTemplateSpecialization { nns, args, .. }) => {
                        (nns, Some(args))
                    }
                    _ => (nb, None),
                };
                let mut acc = self.same_nns(sna, snb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_arg_list_with_sugar(
                        self.old_ast.types.canonical_args(aa),
                        self.new_ast.types.canonical_args(ab),
                        saa,
                        sab,
                        depth + 1,
                    )
                );
                acc
            }
            (
                TypeView::PackExpansion { pattern: pa, num_expansions: na },
                TypeView::PackExpansion { pattern: pb, num_expansions: nb },
            ) => {
                if na != nb {
                    return SigCheck::SignatureChanged;
                }
                let spa = match ov {
                    Some(TypeView::PackExpansion { pattern, .. }) => Some(pattern),
                    _ => None,
                };
                let spb = match nv {
                    Some(TypeView::PackExpansion { pattern, .. }) => Some(pattern),
                    _ => None,
                };
                self.same_type_with_sugar(pa, pb, spa, spb, depth + 1)
            }
            (
                TypeView::PackIndexing { pattern: pa, index: ia, .. },
                TypeView::PackIndexing { pattern: pb, index: ib, .. },
            ) => {
                let (spa, sia) = match ov {
                    Some(TypeView::PackIndexing { pattern, index, .. }) => (Some(pattern), index),
                    _ => (None, ia),
                };
                let (spb, sib) = match nv {
                    Some(TypeView::PackIndexing { pattern, index, .. }) => (Some(pattern), index),
                    _ => (None, ib),
                };
                let mut acc = self.same_type_with_sugar(pa, pb, spa, spb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr_operand(sia, sib, depth + 1));
                acc
            }
            (TypeView::DependentDecltype(pa), TypeView::DependentDecltype(pb)) => {
                let ea = Self::dependent_decltype_expr(self.old_ast, os, pa);
                let eb = Self::dependent_decltype_expr(self.new_ast, ns, pb);
                match (ea, eb) {
                    (Some(ea), Some(eb)) => self.same_expr(ea, eb, depth + 1),
                    _ => SigCheck::ReferentUnmapped,
                }
            }
            (TypeView::Decltype { expr: ea, .. }, TypeView::Decltype { expr: eb, .. }) => {
                self.same_expr(ea, eb, depth + 1)
            }
            (
                TypeView::TypeOf { operand: oa, unqual: ua, .. },
                TypeView::TypeOf { operand: ob, unqual: ub, .. },
            ) => {
                if ua != ub {
                    return SigCheck::SignatureChanged;
                }
                match (oa, ob) {
                    (TypeOfOperand::Type(a), TypeOfOperand::Type(b)) => {
                        let sa = match ov {
                            Some(TypeView::TypeOf { operand: TypeOfOperand::Type(t), .. }) => {
                                Some(t)
                            }
                            _ => None,
                        };
                        let sb = match nv {
                            Some(TypeView::TypeOf { operand: TypeOfOperand::Type(t), .. }) => {
                                Some(t)
                            }
                            _ => None,
                        };
                        self.same_type_with_sugar(a, b, sa, sb, depth + 1)
                    }
                    (TypeOfOperand::Expr(a), TypeOfOperand::Expr(b)) => {
                        self.same_expr(a, b, depth + 1)
                    }
                    _ => SigCheck::SignatureChanged,
                }
            }
            (
                TypeView::UnaryTransform { kind: ka, base: ba, .. },
                TypeView::UnaryTransform { kind: kb, base: bb, .. },
            ) => {
                if ka != kb {
                    return SigCheck::SignatureChanged;
                }
                let sba = match ov {
                    Some(TypeView::UnaryTransform { base, .. }) => Some(base),
                    _ => None,
                };
                let sbb = match nv {
                    Some(TypeView::UnaryTransform { base, .. }) => Some(base),
                    _ => None,
                };
                self.same_type_with_sugar(ba, bb, sba, sbb, depth + 1)
            }
            (
                TypeView::Auto { keyword: ka, deduced: da, concept: ca, args: aa, pack: pa },
                TypeView::Auto { keyword: kb, deduced: db, concept: cb, args: ab, pack: pb },
            ) => {
                if ka != kb || pa != pb {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_opt_type(da, db, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                match (ca, cb) {
                    (None, None) => {}
                    (Some(a), Some(b)) => seq_check!(acc, self.same_entity(a, b, depth + 1)),
                    _ => return SigCheck::SignatureChanged,
                }
                let saa = match ov {
                    Some(TypeView::Auto { args, .. }) => args,
                    _ => aa,
                };
                let sab = match nv {
                    Some(TypeView::Auto { args, .. }) => args,
                    _ => ab,
                };
                seq_check!(acc, self.same_opt_arg_list(saa, sab, depth + 1));
                acc
            }
            (
                TypeView::DeducedTemplateSpecialization { name: na, deduced: da },
                TypeView::DeducedTemplateSpecialization { name: nb, deduced: db },
            ) => {
                let sna = match ov {
                    Some(TypeView::DeducedTemplateSpecialization { name, .. }) => name,
                    _ => na,
                };
                let snb = match nv {
                    Some(TypeView::DeducedTemplateSpecialization { name, .. }) => name,
                    _ => nb,
                };
                let mut acc = self.same_template_name(sna, snb, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_opt_type(da, db, depth + 1));
                acc
            }
            (TypeView::Splice { operand: oa, .. }, TypeView::Splice { operand: ob, .. }) => {
                let soa = match ov {
                    Some(TypeView::Splice { operand, .. }) => operand,
                    _ => oa,
                };
                let sob = match nv {
                    Some(TypeView::Splice { operand, .. }) => operand,
                    _ => ob,
                };
                self.same_expr_operand(soa, sob, depth + 1)
            }
            // Different canonical type constructors (or unexpected sugar): unequal.
            (
                TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::DependentBitInt { .. }
                | TypeView::Pointer(_)
                | TypeView::LValueRef(_)
                | TypeView::RValueRef(_)
                | TypeView::MemberPointer { .. }
                | TypeView::ConstantArray(_)
                | TypeView::IncompleteArray(_)
                | TypeView::VariableArray { .. }
                | TypeView::DependentSizedArray { .. }
                | TypeView::Function(_)
                | TypeView::Record(_)
                | TypeView::Enum(_)
                | TypeView::UnresolvedUsing(_)
                | TypeView::Complex(_)
                | TypeView::Vector { .. }
                | TypeView::DependentVector { .. }
                | TypeView::Atomic(_)
                | TypeView::ExtQual { .. }
                | TypeView::DependentAddrSpace { .. }
                | TypeView::QualifiedArray { .. }
                | TypeView::TemplateTypeParm(_)
                | TypeView::CanonTemplateTypeParm { .. }
                | TypeView::SubstTemplateTypeParmPack { .. }
                | TypeView::TemplateSpecialization { .. }
                | TypeView::InjectedClassName { .. }
                | TypeView::DependentName { .. }
                | TypeView::DependentTemplateSpecialization { .. }
                | TypeView::PackExpansion { .. }
                | TypeView::PackIndexing { .. }
                | TypeView::DependentDecltype(_)
                | TypeView::Decltype { .. }
                | TypeView::TypeOf { .. }
                | TypeView::UnaryTransform { .. }
                | TypeView::Auto { .. }
                | TypeView::DeducedTemplateSpecialization { .. }
                | TypeView::Splice { .. }
                | TypeView::Paren(_)
                | TypeView::Typedef { .. }
                | TypeView::Using { .. }
                | TypeView::Elaborated { .. }
                | TypeView::Decayed { .. }
                | TypeView::Attributed { .. }
                | TypeView::SubstTemplateTypeParm { .. }
                | TypeView::Invalid,
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    fn same_function_proto(
        &mut self,
        fa: &crate::types::FuncProto,
        fb: &crate::types::FuncProto,
        sfa: Option<&crate::types::FuncProto>,
        sfb: Option<&crate::types::FuncProto>,
        depth: u32,
    ) -> SigCheck {
        let ia = fa.info();
        let ib = fb.info();
        let semantic_bits = |i: crate::types::FuncInfo| {
            (
                i.variadic(),
                i.no_proto(),
                i.ref_qual(),
                i.this_quals(),
                i.cc(),
                i.noreturn(),
                i.no_caller_saved_regs(),
                i.regparm(),
                i.sme(),
            )
        };
        if semantic_bits(ia) != semantic_bits(ib) {
            return SigCheck::SignatureChanged;
        }
        let pa = self.old_ast.types.params(fa);
        let pb = self.new_ast.types.params(fb);
        if pa.len() != pb.len() {
            return SigCheck::SignatureChanged;
        }
        for idx in 0..pa.len() {
            if self.old_ast.types.param_abi(ia, idx) != self.new_ast.types.param_abi(ib, idx) {
                return SigCheck::SignatureChanged;
            }
        }
        let mut acc = self.same_type_with_sugar(
            fa.ret(),
            fb.ret(),
            sfa.map(crate::types::FuncProto::ret),
            sfb.map(crate::types::FuncProto::ret),
            depth + 1,
        );
        if acc == SigCheck::SignatureChanged {
            return SigCheck::SignatureChanged;
        }
        let spa = sfa.map(|s| self.old_ast.types.params(s)).filter(|s| s.len() == pa.len());
        let spb = sfb.map(|s| self.new_ast.types.params(s)).filter(|s| s.len() == pb.len());
        for (idx, (&a, &b)) in pa.iter().zip(pb).enumerate() {
            let sa = spa.map(|s| s[idx]);
            let sb = spb.map(|s| s[idx]);
            seq_check!(acc, self.same_type_with_sugar(a, b, sa, sb, depth + 1));
        }
        let exc_a = self.old_ast.types.exc_spec(fa);
        let exc_b = self.new_ast.types.exc_spec(fb);
        let eff_exc_a = match exc_a {
            crate::types::ExcSpec::DependentNoexcept(_) | crate::types::ExcSpec::Dynamic(_) => {
                sfa.map_or(exc_a, |s| self.old_ast.types.exc_spec(s))
            }
            _ => exc_a,
        };
        let eff_exc_b = match exc_b {
            crate::types::ExcSpec::DependentNoexcept(_) | crate::types::ExcSpec::Dynamic(_) => {
                sfb.map_or(exc_b, |s| self.new_ast.types.exc_spec(s))
            }
            _ => exc_b,
        };
        seq_check!(acc, self.same_exc_spec(eff_exc_a, eff_exc_b, depth + 1));
        acc
    }

    fn same_exc_spec(
        &mut self,
        a: crate::types::ExcSpec,
        b: crate::types::ExcSpec,
        depth: u32,
    ) -> SigCheck {
        use crate::types::{ExcSpec, NoexceptValue};
        match (a, b) {
            (ExcSpec::None, ExcSpec::None)
            | (ExcSpec::Nothrow, ExcSpec::Nothrow)
            | (ExcSpec::DynamicNone, ExcSpec::DynamicNone)
            | (ExcSpec::NothrowAttr, ExcSpec::NothrowAttr)
            | (ExcSpec::BasicNoexcept, ExcSpec::BasicNoexcept) => SigCheck::Equal,
            (ExcSpec::DependentNoexcept(pa), ExcSpec::DependentNoexcept(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (
                ExcSpec::NoexceptExpr { expr: ea, value: NoexceptValue::Dependent(_) },
                ExcSpec::DependentNoexcept(pb),
            ) => self
                .new_ast
                .types
                .profile_expr(pb)
                .map_or(SigCheck::ReferentUnmapped, |eb| self.same_expr(ea, eb, depth + 1)),
            (
                ExcSpec::DependentNoexcept(pa),
                ExcSpec::NoexceptExpr { expr: eb, value: NoexceptValue::Dependent(_) },
            ) => self
                .old_ast
                .types
                .profile_expr(pa)
                .map_or(SigCheck::ReferentUnmapped, |ea| self.same_expr(ea, eb, depth + 1)),
            (
                ExcSpec::NoexceptExpr { expr: ea, value: va },
                ExcSpec::NoexceptExpr { expr: eb, value: vb },
            ) => match (va, vb) {
                (NoexceptValue::True, NoexceptValue::True)
                | (NoexceptValue::False, NoexceptValue::False) => SigCheck::Equal,
                _ => self.same_expr(ea, eb, depth + 1),
            },
            (ExcSpec::Dynamic(la), ExcSpec::Dynamic(lb)) => {
                let ta = self.old_ast.types.type_list_types(la);
                let tb = self.new_ast.types.type_list_types(lb);
                if ta.len() != tb.len() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = SigCheck::Equal;
                for (&x, &y) in ta.iter().zip(tb) {
                    seq_check!(acc, self.same_type(x, y, depth + 1));
                }
                acc
            }
            (ExcSpec::Deferred(da), ExcSpec::Deferred(db)) => {
                if self.active_fn == Some((da, db)) {
                    SigCheck::Equal
                } else {
                    self.same_entity(da, db, depth + 1)
                }
            }
            (
                ExcSpec::None
                | ExcSpec::Nothrow
                | ExcSpec::DynamicNone
                | ExcSpec::NothrowAttr
                | ExcSpec::BasicNoexcept
                | ExcSpec::NoexceptExpr { .. }
                | ExcSpec::Dynamic(_)
                | ExcSpec::DependentNoexcept(_)
                | ExcSpec::Deferred(_),
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    fn same_expr_operand(&mut self, a: ExprOperand, b: ExprOperand, depth: u32) -> SigCheck {
        match (a, b) {
            (ExprOperand::Expr(ea), ExprOperand::Expr(eb)) => self.same_expr(ea, eb, depth + 1),
            (ExprOperand::Profile(pa), ExprOperand::Profile(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (ExprOperand::Expr(ea), ExprOperand::Profile(pb)) => self
                .new_ast
                .types
                .profile_expr(pb)
                .map_or(SigCheck::ReferentUnmapped, |eb| self.same_expr(ea, eb, depth + 1)),
            (ExprOperand::Profile(pa), ExprOperand::Expr(eb)) => self
                .old_ast
                .types
                .profile_expr(pa)
                .map_or(SigCheck::ReferentUnmapped, |ea| self.same_expr(ea, eb, depth + 1)),
        }
    }

    fn same_profile(&mut self, a: ProfileId, b: ProfileId, depth: u32) -> SigCheck {
        let (Some(ea), Some(eb)) =
            (self.old_ast.types.profile_expr(a), self.new_ast.types.profile_expr(b))
        else {
            return SigCheck::ReferentUnmapped;
        };
        self.same_expr(ea, eb, depth + 1)
    }

    fn same_nns(&mut self, a: NnsId, b: NnsId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let ca = self.old_ast.types.canonical_nns(a);
        let cb = self.new_ast.types.canonical_nns(b);
        match (self.old_ast.types.nns_view(ca), self.new_ast.types.nns_view(cb)) {
            (Nns::Global, Nns::Global) => SigCheck::Equal,
            (Nns::Namespace { ns: na, .. }, Nns::Namespace { ns: nb, .. })
            | (Nns::NamespaceAlias { ns: na, .. }, Nns::NamespaceAlias { ns: nb, .. })
            | (Nns::Namespace { ns: na, .. }, Nns::NamespaceAlias { ns: nb, .. })
            | (Nns::NamespaceAlias { ns: na, .. }, Nns::Namespace { ns: nb, .. }) => {
                self.same_entity(na, nb, depth + 1)
            }
            (Nns::Type { ty: ta, .. }, Nns::Type { ty: tb, .. }) => {
                let sta = match self.old_ast.types.nns_view(a) {
                    Nns::Type { ty, .. } => Some(ty),
                    _ => None,
                };
                let stb = match self.new_ast.types.nns_view(b) {
                    Nns::Type { ty, .. } => Some(ty),
                    _ => None,
                };
                self.same_type_with_sugar(ta, tb, sta, stb, depth + 1)
            }
            (
                Nns::Identifier { prefix: pa, name: sa },
                Nns::Identifier { prefix: pb, name: sb },
            ) => {
                if self.old_ast.symbols().as_str(sa) != self.new_ast.symbols().as_str(sb) {
                    return SigCheck::SignatureChanged;
                }
                let spa = match self.old_ast.types.nns_view(a) {
                    Nns::Identifier { prefix, .. } => prefix,
                    _ => pa,
                };
                let spb = match self.new_ast.types.nns_view(b) {
                    Nns::Identifier { prefix, .. } => prefix,
                    _ => pb,
                };
                self.same_opt_nns(spa, spb, depth + 1)
            }
            (Nns::Splice(ea), Nns::Splice(eb)) => self.same_expr(ea, eb, depth + 1),
            (
                Nns::Global
                | Nns::Namespace { .. }
                | Nns::NamespaceAlias { .. }
                | Nns::Type { .. }
                | Nns::Identifier { .. }
                | Nns::Splice(_),
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    fn same_opt_nns(&mut self, a: Option<NnsId>, b: Option<NnsId>, depth: u32) -> SigCheck {
        match (a, b) {
            (None, None) => SigCheck::Equal,
            (Some(a), Some(b)) => self.same_nns(a, b, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    #[allow(clippy::too_many_lines, reason = "exhaustive TemplateName comparator")]
    fn same_template_name(&mut self, a: TemplateNameId, b: TemplateNameId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let ca = self.old_ast.types.canonical_template_name(a);
        let cb = self.new_ast.types.canonical_template_name(b);
        let sa = Self::peel_template_name(self.old_ast, a);
        let sb = Self::peel_template_name(self.new_ast, b);
        match (self.old_ast.types.template_name_view(ca), self.new_ast.types.template_name_view(cb))
        {
            (TemplateName::Template(da), TemplateName::Template(db)) => {
                self.same_entity(da, db, depth + 1)
            }
            (
                TemplateName::DependentIdentifier { nns: na, name: sym_a },
                TemplateName::DependentIdentifier { nns: nb, name: sym_b },
            ) => {
                if self.old_ast.symbols().as_str(sym_a) != self.new_ast.symbols().as_str(sym_b) {
                    return SigCheck::SignatureChanged;
                }
                let sna = match self.old_ast.types.template_name_view(sa) {
                    TemplateName::DependentIdentifier { nns, .. } => nns,
                    _ => na,
                };
                let snb = match self.new_ast.types.template_name_view(sb) {
                    TemplateName::DependentIdentifier { nns, .. } => nns,
                    _ => nb,
                };
                self.same_nns(sna, snb, depth + 1)
            }
            (
                TemplateName::DependentOperator { nns: na, op: oa },
                TemplateName::DependentOperator { nns: nb, op: ob },
            ) => {
                if oa != ob {
                    return SigCheck::SignatureChanged;
                }
                let sna = match self.old_ast.types.template_name_view(sa) {
                    TemplateName::DependentOperator { nns, .. } => nns,
                    _ => na,
                };
                let snb = match self.new_ast.types.template_name_view(sb) {
                    TemplateName::DependentOperator { nns, .. } => nns,
                    _ => nb,
                };
                self.same_nns(sna, snb, depth + 1)
            }
            (
                TemplateName::CanonTemplateTemplateParm { depth: da, index: ia, pack: pa },
                TemplateName::CanonTemplateTemplateParm { depth: db, index: ib, pack: pb },
            )
            | (
                TemplateName::TemplateTemplateParm { depth: da, index: ia, pack: pa, .. },
                TemplateName::TemplateTemplateParm { depth: db, index: ib, pack: pb, .. },
            ) => SigCheck::from_bool(da == db && ia == ib && pa == pb),
            (
                TemplateName::SubstTemplateTemplateParmPack { index: ia, args: aa, .. },
                TemplateName::SubstTemplateTemplateParmPack { index: ib, args: ab, .. },
            ) => {
                if ia != ib {
                    return SigCheck::SignatureChanged;
                }
                let saa = match self.old_ast.types.template_name_view(sa) {
                    TemplateName::SubstTemplateTemplateParmPack { args, .. } => Some(args),
                    _ => None,
                };
                let sab = match self.new_ast.types.template_name_view(sb) {
                    TemplateName::SubstTemplateTemplateParmPack { args, .. } => Some(args),
                    _ => None,
                };
                self.same_arg_list_with_sugar(aa, ab, saa, sab, depth + 1)
            }
            (TemplateName::Overloaded(sa), TemplateName::Overloaded(sb)) => {
                let da = self.old_ast.types.name_decls(sa);
                let db = self.new_ast.types.name_decls(sb);
                self.same_entity_set_bijection(da, db, depth + 1)
            }
            (TemplateName::SpliceProfile(pa), TemplateName::SpliceProfile(pb)) => {
                let ea = match self.old_ast.types.template_name_view(sa) {
                    TemplateName::Splice { expr, .. } => Some(expr),
                    _ => self.old_ast.types.profile_expr(pa),
                };
                let eb = match self.new_ast.types.template_name_view(sb) {
                    TemplateName::Splice { expr, .. } => Some(expr),
                    _ => self.new_ast.types.profile_expr(pb),
                };
                match (ea, eb) {
                    (Some(ea), Some(eb)) => self.same_expr(ea, eb, depth + 1),
                    _ => SigCheck::ReferentUnmapped,
                }
            }
            (TemplateName::Splice { expr: ea, .. }, TemplateName::Splice { expr: eb, .. }) => {
                self.same_expr(ea, eb, depth + 1)
            }
            // Sugar forms that canonical_template_name strips (`Qualified`,
            // `SubstTemplateTemplateParm`, `Using`) and mismatched variants.
            (
                TemplateName::Template(_)
                | TemplateName::Qualified { .. }
                | TemplateName::DependentIdentifier { .. }
                | TemplateName::DependentOperator { .. }
                | TemplateName::TemplateTemplateParm { .. }
                | TemplateName::CanonTemplateTemplateParm { .. }
                | TemplateName::SubstTemplateTemplateParm { .. }
                | TemplateName::SubstTemplateTemplateParmPack { .. }
                | TemplateName::Using { .. }
                | TemplateName::Overloaded(_)
                | TemplateName::Splice { .. }
                | TemplateName::SpliceProfile(_),
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    fn same_opt_arg_list(
        &mut self,
        a: Option<ArgListId>,
        b: Option<ArgListId>,
        depth: u32,
    ) -> SigCheck {
        match (a, b) {
            (None, None) => SigCheck::Equal,
            (Some(a), Some(b)) => self.same_arg_list(a, b, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    fn same_arg_list(&mut self, a: ArgListId, b: ArgListId, depth: u32) -> SigCheck {
        self.same_arg_list_with_sugar(
            self.old_ast.types.canonical_args(a),
            self.new_ast.types.canonical_args(b),
            Some(a),
            Some(b),
            depth,
        )
    }

    #[allow(clippy::too_many_lines, reason = "exhaustive TemplateArg comparator")]
    fn same_arg_list_with_sugar(
        &mut self,
        a: ArgListId,
        b: ArgListId,
        sa: Option<ArgListId>,
        sb: Option<ArgListId>,
        depth: u32,
    ) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let aa = self.old_ast.types.args(a);
        let ab = self.new_ast.types.args(b);
        if aa.len() != ab.len() {
            return SigCheck::SignatureChanged;
        }
        let saa = sa.map(|l| self.old_ast.types.args(l));
        let sab = sb.map(|l| self.new_ast.types.args(l));
        let mut acc = SigCheck::Equal;
        for (idx, (&x, &y)) in aa.iter().zip(ab).enumerate() {
            let cx = self.old_ast.types.canonical_arg(x);
            let cy = self.new_ast.types.canonical_arg(y);
            let sx = saa
                .and_then(|s| s.get(idx).copied())
                .filter(|&arg| self.old_ast.types.canonical_arg(arg) == cx);
            let sy = sab
                .and_then(|s| s.get(idx).copied())
                .filter(|&arg| self.new_ast.types.canonical_arg(arg) == cy);
            let step = match (cx.view(), cy.view()) {
                (ArgView::Null, ArgView::Null) => SigCheck::Equal,
                (ArgView::Type(ta), ArgView::Type(tb)) => {
                    let sta = sx.and_then(|arg| match arg.view() {
                        ArgView::Type(q) => Some(q),
                        _ => None,
                    });
                    let stb = sy.and_then(|arg| match arg.view() {
                        ArgView::Type(q) => Some(q),
                        _ => None,
                    });
                    self.same_type_with_sugar(ta, tb, sta, stb, depth + 1)
                }
                (ArgView::Value { ty: ta, value: va }, ArgView::Value { ty: tb, value: vb }) => {
                    let sta = sx.and_then(|arg| match arg.view() {
                        ArgView::Value { ty, .. } => Some(ty),
                        _ => None,
                    });
                    let stb = sy.and_then(|arg| match arg.view() {
                        ArgView::Value { ty, .. } => Some(ty),
                        _ => None,
                    });
                    let t = self.same_type_with_sugar(ta, tb, sta, stb, depth + 1);
                    if t == SigCheck::SignatureChanged {
                        SigCheck::SignatureChanged
                    } else {
                        t.combine(self.same_const_value(va, vb, depth + 1))
                    }
                }
                (ArgView::Template(na), ArgView::Template(nb)) => {
                    let sna = sx
                        .and_then(|arg| match arg.view() {
                            ArgView::Template(n) => Some(n),
                            _ => None,
                        })
                        .unwrap_or(na);
                    let snb = sy
                        .and_then(|arg| match arg.view() {
                            ArgView::Template(n) => Some(n),
                            _ => None,
                        })
                        .unwrap_or(nb);
                    self.same_template_name(sna, snb, depth + 1)
                }
                (
                    ArgView::TemplateExpansion { name: na, num_expansions: xa },
                    ArgView::TemplateExpansion { name: nb, num_expansions: xb },
                ) => {
                    if xa == xb {
                        let sna = sx
                            .and_then(|arg| match arg.view() {
                                ArgView::TemplateExpansion { name, .. } => Some(name),
                                _ => None,
                            })
                            .unwrap_or(na);
                        let snb = sy
                            .and_then(|arg| match arg.view() {
                                ArgView::TemplateExpansion { name, .. } => Some(name),
                                _ => None,
                            })
                            .unwrap_or(nb);
                        self.same_template_name(sna, snb, depth + 1)
                    } else {
                        SigCheck::SignatureChanged
                    }
                }
                (ArgView::Profile(pa), ArgView::Profile(pb)) => {
                    let ea = match sx.map(|arg| arg.view()) {
                        Some(ArgView::Expr { expr, .. }) => Some(expr),
                        _ => self.old_ast.types.profile_expr(pa),
                    };
                    let eb = match sy.map(|arg| arg.view()) {
                        Some(ArgView::Expr { expr, .. }) => Some(expr),
                        _ => self.new_ast.types.profile_expr(pb),
                    };
                    match (ea, eb) {
                        (Some(ea), Some(eb)) => self.same_expr(ea, eb, depth + 1),
                        _ => SigCheck::ReferentUnmapped,
                    }
                }
                (ArgView::Expr { expr: ea, .. }, ArgView::Expr { expr: eb, .. }) => {
                    self.same_expr(ea, eb, depth + 1)
                }
                (ArgView::Expr { expr: ea, .. }, ArgView::Profile(pb)) => {
                    let eb = match sy.map(|arg| arg.view()) {
                        Some(ArgView::Expr { expr, .. }) => Some(expr),
                        _ => self.new_ast.types.profile_expr(pb),
                    };
                    eb.map_or(SigCheck::ReferentUnmapped, |eb| self.same_expr(ea, eb, depth + 1))
                }
                (ArgView::Profile(pa), ArgView::Expr { expr: eb, .. }) => {
                    let ea = match sx.map(|arg| arg.view()) {
                        Some(ArgView::Expr { expr, .. }) => Some(expr),
                        _ => self.old_ast.types.profile_expr(pa),
                    };
                    ea.map_or(SigCheck::ReferentUnmapped, |ea| self.same_expr(ea, eb, depth + 1))
                }
                (ArgView::Pack(pa), ArgView::Pack(pb)) => {
                    let spa = sx.and_then(|arg| match arg.view() {
                        ArgView::Pack(p) => Some(p),
                        _ => None,
                    });
                    let spb = sy.and_then(|arg| match arg.view() {
                        ArgView::Pack(p) => Some(p),
                        _ => None,
                    });
                    self.same_arg_list_with_sugar(pa, pb, spa, spb, depth + 1)
                }
                (
                    ArgView::Null
                    | ArgView::Type(_)
                    | ArgView::Value { .. }
                    | ArgView::Template(_)
                    | ArgView::TemplateExpansion { .. }
                    | ArgView::Profile(_)
                    | ArgView::Expr { .. }
                    | ArgView::Pack(_),
                    _,
                ) => SigCheck::SignatureChanged,
            };
            seq_check!(acc, step);
        }
        acc
    }

    #[allow(clippy::too_many_lines)]
    fn same_const_value(&mut self, a: ConstValueId, b: ConstValueId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        match (self.old_ast.consts.get(a), self.new_ast.consts.get(b)) {
            (ConstValue::Scalar(sa), ConstValue::Scalar(sb)) => match (sa, sb) {
                (
                    Scalar::Int { ty: ta, signed: sga, bits: ba },
                    Scalar::Int { ty: tb, signed: sgb, bits: bb },
                ) => {
                    if sga != sgb || ba.width() != bb.width() || ba.words() != bb.words() {
                        return SigCheck::SignatureChanged;
                    }
                    self.same_type(ta, tb, depth + 1)
                }
                (Scalar::Bool { ty: ta, value: va }, Scalar::Bool { ty: tb, value: vb }) => {
                    if va != vb {
                        return SigCheck::SignatureChanged;
                    }
                    self.same_type(ta, tb, depth + 1)
                }
                (
                    Scalar::Float { ty: ta, kind: ka, bits: ba },
                    Scalar::Float { ty: tb, kind: kb, bits: bb },
                ) => {
                    if ka != kb || ba != bb {
                        return SigCheck::SignatureChanged;
                    }
                    self.same_type(ta, tb, depth + 1)
                }
                (Scalar::Null { ty: ta, kind: ka }, Scalar::Null { ty: tb, kind: kb }) => {
                    if ka != kb {
                        return SigCheck::SignatureChanged;
                    }
                    self.same_type(ta, tb, depth + 1)
                }
                (
                    Scalar::Pointer {
                        ty: ta,
                        base: ba,
                        offset: oa,
                        designated: da,
                        past: pa,
                        unions: ua,
                    },
                    Scalar::Pointer {
                        ty: tb,
                        base: bb,
                        offset: ob,
                        designated: db,
                        past: pb,
                        unions: ub,
                    },
                ) => {
                    if oa != ob || pa != pb || ua.is_none() != ub.is_none() {
                        return SigCheck::SignatureChanged;
                    }
                    let mut acc = SigCheck::Equal;
                    if !ua.is_none() {
                        // L3 fix: check union_path slice lengths before zipping.
                        let up_a = self.old_ast.consts.union_path(ua);
                        let up_b = self.new_ast.consts.union_path(ub);
                        if up_a.len() != up_b.len() {
                            return SigCheck::SignatureChanged;
                        }
                        for (&fa, &fb) in up_a.iter().zip(up_b) {
                            seq_check!(acc, self.same_entity(fa, fb, depth + 1));
                        }
                    }
                    seq_check!(acc, self.same_type(ta, tb, depth + 1));
                    seq_check!(acc, self.same_opt_type(da, db, depth + 1));
                    seq_check!(acc, self.same_ptr_base(ba, bb, depth + 1));
                    acc
                }
                (
                    Scalar::MemberPtr { ty: ta, member: ma, kind: ka, derived: da, path: pa },
                    Scalar::MemberPtr { ty: tb, member: mb, kind: kb, derived: db, path: pb },
                ) => {
                    if ka != kb || da != db || pa.len() != pb.len() {
                        return SigCheck::SignatureChanged;
                    }
                    let mut acc = self.same_type(ta, tb, depth + 1);
                    if acc == SigCheck::SignatureChanged {
                        return SigCheck::SignatureChanged;
                    }
                    seq_check!(acc, self.same_entity(ma, mb, depth + 1));
                    for (&x, &y) in pa.iter().zip(pb) {
                        seq_check!(acc, self.same_entity(x, y, depth + 1));
                    }
                    acc
                }
                (
                    Scalar::Reflection { ty: ta, id: ia, alignment: aa },
                    Scalar::Reflection { ty: tb, id: ib, alignment: ab },
                ) => {
                    // Layout queries can observe a difference even when
                    // reflection equality uses the same canonical identity.
                    if aa != ab {
                        return SigCheck::SignatureChanged;
                    }
                    let mut acc = self.same_type(ta, tb, depth + 1);
                    if acc == SigCheck::SignatureChanged {
                        return SigCheck::SignatureChanged;
                    }
                    seq_check!(acc, self.same_reflection(ia, ib, depth + 1));
                    acc
                }
                (
                    Scalar::Int { .. }
                    | Scalar::Bool { .. }
                    | Scalar::Float { .. }
                    | Scalar::Null { .. }
                    | Scalar::Pointer { .. }
                    | Scalar::MemberPtr { .. }
                    | Scalar::Reflection { .. },
                    _,
                ) => SigCheck::SignatureChanged,
            },
            (ConstValue::Aggregate(ia), ConstValue::Aggregate(ib)) => {
                if ia.bytes != ib.bytes
                    || ia.padding != ib.padding
                    || ia.relocs.len() != ib.relocs.len()
                    || ia.unions.len() != ib.unions.len()
                {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_type(ia.ty, ib.ty, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                for (ra, rb) in ia.relocs.iter().zip(ib.relocs) {
                    if ra.at != rb.at {
                        return SigCheck::SignatureChanged;
                    }
                    seq_check!(acc, self.same_const_value(ra.value, rb.value, depth + 1));
                }
                for (ua, ub) in ia.unions.iter().zip(ib.unions) {
                    if ua.at != ub.at {
                        return SigCheck::SignatureChanged;
                    }
                    seq_check!(acc, self.same_entity(ua.field, ub.field, depth + 1));
                }
                acc
            }
            (ConstValue::Scalar(_), ConstValue::Aggregate(_))
            | (ConstValue::Aggregate(_), ConstValue::Scalar(_)) => SigCheck::SignatureChanged,
        }
    }

    fn same_ptr_base(&mut self, a: PtrBase, b: PtrBase, depth: u32) -> SigCheck {
        match (a, b) {
            (PtrBase::Decl(da), PtrBase::Decl(db))
            | (PtrBase::Function(da), PtrBase::Function(db)) => self.same_entity(da, db, depth + 1),
            (PtrBase::Const(ca), PtrBase::Const(cb)) => self.same_const_value(ca, cb, depth + 1),
            (PtrBase::TypeInfo(ta), PtrBase::TypeInfo(tb)) => self.same_type(ta, tb, depth + 1),
            (PtrBase::Absolute, PtrBase::Absolute) => SigCheck::Equal,
            _ => SigCheck::SignatureChanged,
        }
    }

    /// Projects a C++26 `std::meta::info` reflection pair `(ia, ib)` across
    /// `P` and `P'` under the current correspondence `R` (MED-1,
    /// spec/ast.md §4.3.3).
    ///
    /// Preserves top-level alias/typedef identity for `Reflectee::Type` per
    /// `[expr.reflect]/6` (`Ast::reflection_type`), projects every entity,
    /// template, value, object, base-specifier, function-parameter, and
    /// declaration-attached annotation under `R`, and fails closed
    /// (`ReferentUnmapped`) for base-specifier, unattached and unevaluated
    /// annotations and for a `DataMemberSpec` whose description is not in
    /// `ReflectionTable::dms` (every finished parse has it there).
    #[allow(clippy::too_many_lines, reason = "exhaustive Reflectee comparator across all 12 kinds")]
    fn same_reflection(&mut self, ia: ReflectionId, ib: ReflectionId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        match (self.old_ast.reflections.get(ia), self.new_ast.reflections.get(ib)) {
            (Reflectee::Null, Reflectee::Null) => SigCheck::Equal,
            (Reflectee::Type(ta), Reflectee::Type(tb)) => {
                if ta.quals() != tb.quals() {
                    return SigCheck::SignatureChanged;
                }
                match (self.old_ast.types.view(ta.ty()), self.new_ast.types.view(tb.ty())) {
                    (
                        TypeView::Typedef { decl: da, underlying: ua },
                        TypeView::Typedef { decl: db, underlying: ub },
                    ) => {
                        let mut acc = self.same_entity(da, db, depth + 1);
                        if acc == SigCheck::SignatureChanged {
                            return SigCheck::SignatureChanged;
                        }
                        seq_check!(acc, self.same_type(ua, ub, depth + 1));
                        acc
                    }
                    (
                        TypeView::TemplateSpecialization {
                            name: na,
                            args: aa,
                            underlying: Some(ua),
                            alias: true,
                        },
                        TypeView::TemplateSpecialization {
                            name: nb,
                            args: ab,
                            underlying: Some(ub),
                            alias: true,
                        },
                    ) => {
                        let mut acc = self.same_template_name(na, nb, depth + 1);
                        if acc == SigCheck::SignatureChanged {
                            return SigCheck::SignatureChanged;
                        }
                        seq_check!(acc, self.same_arg_list(aa, ab, depth + 1));
                        seq_check!(acc, self.same_type(ua, ub, depth + 1));
                        acc
                    }
                    (
                        TypeView::Typedef { .. }
                        | TypeView::TemplateSpecialization { alias: true, .. },
                        _,
                    )
                    | (
                        _,
                        TypeView::Typedef { .. }
                        | TypeView::TemplateSpecialization { alias: true, .. },
                    ) => SigCheck::SignatureChanged,
                    _ => self.same_type(ta, tb, depth + 1),
                }
            }
            (Reflectee::Decl(da), Reflectee::Decl(db))
            | (Reflectee::Namespace(da), Reflectee::Namespace(db))
            | (Reflectee::NamespaceAlias(da), Reflectee::NamespaceAlias(db)) => {
                self.same_entity(da, db, depth + 1)
            }
            (Reflectee::Template(na), Reflectee::Template(nb)) => {
                self.same_template_name(na, nb, depth + 1)
            }
            (Reflectee::Value(va), Reflectee::Value(vb))
            | (Reflectee::Object(va), Reflectee::Object(vb)) => {
                self.same_const_value(va, vb, depth + 1)
            }
            (Reflectee::BaseSpec(da, idx_a), Reflectee::BaseSpec(db, idx_b))
            | (Reflectee::FnParam(da, idx_a), Reflectee::FnParam(db, idx_b)) => {
                if idx_a != idx_b {
                    return SigCheck::SignatureChanged;
                }
                self.same_entity(da, db, depth + 1)
            }
            (Reflectee::DataMemberSpec(da), Reflectee::DataMemberSpec(db)) => {
                let (Some(a), Some(b)) = (
                    self.old_ast.reflections.dms(da).cloned(),
                    self.new_ast.reflections.dms(db).cloned(),
                ) else {
                    // No description: the parse has not finished, or a
                    // caller replaced the table. Fail closed.
                    return SigCheck::ReferentUnmapped;
                };
                if a.alignment != b.alignment
                    || a.bit_width != b.bit_width
                    || a.nua != b.nua
                    || a.annotations.len() != b.annotations.len()
                {
                    return SigCheck::SignatureChanged;
                }
                match (a.name, b.name) {
                    (None, None) => {}
                    (Some(sa), Some(sb))
                        if self.old_ast.symbols().as_str(sa)
                            == self.new_ast.symbols().as_str(sb) => {}
                    _ => return SigCheck::SignatureChanged,
                }
                let mut acc = self.same_type(a.ty, b.ty, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                for (&ra, &rb) in a.annotations.iter().zip(&b.annotations) {
                    seq_check!(acc, self.same_reflection(ra, rb, depth + 1));
                }
                acc
            }
            (Reflectee::Annotation(aa), Reflectee::Annotation(ab)) => {
                let oa = *self.old_ast.annots.get(aa);
                let na = *self.new_ast.annots.get(ab);
                let oi = self
                    .old_ast
                    .lists
                    .iter::<AnnId>(self.old_ast.annots.of_decl(oa.decl))
                    .position(|id| id == aa);
                let ni = self
                    .new_ast
                    .lists
                    .iter::<AnnId>(self.new_ast.annots.of_decl(na.decl))
                    .position(|id| id == ab);
                let (Some(oi), Some(ni)) = (oi, ni) else {
                    // Base-specifier or unattached annotation: fail closed.
                    return SigCheck::ReferentUnmapped;
                };
                if oi != ni {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_entity(oa.decl, na.decl, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_type(oa.written_type, na.written_type, depth + 1));
                match (oa.value, na.value) {
                    (Some(va), Some(vb)) => {
                        seq_check!(acc, self.same_const_value(va, vb, depth + 1));
                    }
                    _ => return SigCheck::ReferentUnmapped,
                }
                acc
            }
            (
                Reflectee::Null
                | Reflectee::Type(_)
                | Reflectee::Decl(_)
                | Reflectee::Namespace(_)
                | Reflectee::NamespaceAlias(_)
                | Reflectee::Template(_)
                | Reflectee::Value(_)
                | Reflectee::Object(_)
                | Reflectee::BaseSpec(..)
                | Reflectee::DataMemberSpec(_)
                | Reflectee::Annotation(_)
                | Reflectee::FnParam(..),
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    fn unwrap_transparent_expr(ast: &Ast, mut e: ExprId) -> ExprId {
        for _ in 0..32 {
            let n = ast.exprs.get(e);
            match n.kind() {
                EK::ImplicitCastExpr
                | EK::ConstantExpr
                | EK::MaterializeTemporaryExpr
                | EK::CXXBindTemporaryExpr
                | EK::ExprWithCleanups => {
                    let Some(inner) = ExprId::from_raw(n.a()) else { break };
                    e = inner;
                }
                EK::SubstNonTypeTemplateParmExpr => {
                    let Some(inner) = ExprId::from_raw(n.b()) else { break };
                    e = inner;
                }
                _ => break,
            }
        }
        e
    }

    fn same_opt_expr(&mut self, a: Option<ExprId>, b: Option<ExprId>, depth: u32) -> SigCheck {
        match (a, b) {
            (None, None) => SigCheck::Equal,
            (Some(a), Some(b)) => self.same_expr(a, b, depth + 1),
            _ => SigCheck::SignatureChanged,
        }
    }

    fn same_expr_list(&mut self, a: ListId, b: ListId, depth: u32) -> SigCheck {
        let la = self.old_ast.lists.get(a);
        let lb = self.new_ast.lists.get(b);
        if la.len() != lb.len() {
            return SigCheck::SignatureChanged;
        }
        let mut acc = SigCheck::Equal;
        for (&x, &y) in la.iter().zip(lb) {
            seq_check!(acc, self.same_expr(ExprId::new(x), ExprId::new(y), depth + 1));
        }
        acc
    }

    fn same_decl_name(
        &mut self,
        a: Option<crate::names::DeclName>,
        b: Option<crate::names::DeclName>,
        depth: u32,
    ) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let (Some(a), Some(b)) = (a, b) else {
            return SigCheck::SignatureChanged;
        };
        match (self.old_ast.names.view(a), self.new_ast.names.view(b)) {
            (DeclNameView::Empty, DeclNameView::Empty) => SigCheck::Equal,
            (DeclNameView::Identifier(sa), DeclNameView::Identifier(sb))
            | (DeclNameView::LiteralOperator(sa), DeclNameView::LiteralOperator(sb)) => {
                SigCheck::from_bool(
                    self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb),
                )
            }
            (DeclNameView::Operator(oa), DeclNameView::Operator(ob)) => {
                SigCheck::from_bool(oa == ob)
            }
            (DeclNameView::Constructor(ta), DeclNameView::Constructor(tb))
            | (DeclNameView::Destructor(ta), DeclNameView::Destructor(tb)) => {
                self.same_type(QualType::unqual(ta), QualType::unqual(tb), depth + 1)
            }
            (DeclNameView::Conversion(ta), DeclNameView::Conversion(tb)) => {
                self.same_type(ta, tb, depth + 1)
            }
            (DeclNameView::DeductionGuide(da), DeclNameView::DeductionGuide(db)) => {
                self.same_entity(da, db, depth + 1)
            }
            (
                DeclNameView::Empty
                | DeclNameView::Identifier(_)
                | DeclNameView::Constructor(_)
                | DeclNameView::Destructor(_)
                | DeclNameView::Conversion(_)
                | DeclNameView::Operator(_)
                | DeclNameView::LiteralOperator(_)
                | DeclNameView::DeductionGuide(_),
                _,
            ) => SigCheck::SignatureChanged,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "structural expression comparator for constraints and dependent exprs"
    )]
    fn same_expr(&mut self, old_e: ExprId, new_e: ExprId, depth: u32) -> SigCheck {
        if depth > MAX_DEPTH {
            self.hit_depth_cap = true;
            return SigCheck::ReferentUnmapped;
        }
        let oe = Self::unwrap_transparent_expr(self.old_ast, old_e);
        let ne = Self::unwrap_transparent_expr(self.new_ast, new_e);
        let ox = &self.old_ast.exprs;
        let nx = &self.new_ast.exprs;
        let on = *ox.get(oe);
        let nn = *nx.get(ne);
        if on.kind() != nn.kind() {
            return SigCheck::SignatureChanged;
        }
        match on.kind() {
            EK::ConceptSpecializationExpr => {
                let (Some(oc), Some(nc)) = (DeclId::from_raw(on.a()), DeclId::from_raw(nn.a()))
                else {
                    return SigCheck::SignatureChanged;
                };
                let mut acc = self.same_entity(oc, nc, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        ArgListId::from_raw(on.b()),
                        ArgListId::from_raw(nn.b()),
                        depth + 1,
                    )
                );
                acc
            }
            EK::DeclRefExpr => {
                let mut acc = self.same_entity(ox.decl(oe), nx.decl(ne), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        ox.decl_ref_extra(oe).and_then(|r| r.template_args),
                        nx.decl_ref_extra(ne).and_then(|r| r.template_args),
                        depth + 1,
                    )
                );
                acc
            }
            EK::MemberExpr => {
                if on.has(ExprFlags::ARROW) != nn.has(ExprFlags::ARROW) {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_entity(ox.decl(oe), nx.decl(ne), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        ox.decl_ref_extra(oe).and_then(|r| r.template_args),
                        nx.decl_ref_extra(ne).and_then(|r| r.template_args),
                        depth + 1,
                    )
                );
                seq_check!(
                    acc,
                    self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                );
                acc
            }
            EK::DependentScopeDeclRefExpr => {
                let mut acc = self.same_decl_name(
                    crate::names::DeclName::from_raw(on.b()),
                    crate::names::DeclName::from_raw(nn.b()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_nns(NnsId::from_raw(on.a()), NnsId::from_raw(nn.a()), depth + 1)
                );
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
                );
                acc
            }
            EK::UnresolvedLookupExpr => {
                if (on.aux() & 1) != (nn.aux() & 1) {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_decl_name(
                    crate::names::DeclName::from_raw(on.a()),
                    crate::names::DeclName::from_raw(nn.a()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_nns(
                        self.old_ast.templates.expr_nns.get(oe).copied(),
                        self.new_ast.templates.expr_nns.get(ne).copied(),
                        depth + 1,
                    )
                );
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
                );
                let old_cands = self.old_ast.unresolved_decls(oe);
                let new_cands = self.new_ast.unresolved_decls(ne);
                if !old_cands.is_empty() || !new_cands.is_empty() {
                    seq_check!(
                        acc,
                        self.same_entity_set_bijection(&old_cands, &new_cands, depth + 1)
                    );
                }
                acc
            }
            EK::CXXDependentScopeMemberExpr => {
                let ob = ExprId::from_raw(on.a());
                let nb = ExprId::from_raw(nn.a());
                let o_arrow = ob.is_some() && (on.aux() & 1) != 0;
                let n_arrow = nb.is_some() && (nn.aux() & 1) != 0;
                if o_arrow != n_arrow {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_decl_name(
                    crate::names::DeclName::from_raw(on.b()),
                    crate::names::DeclName::from_raw(nn.b()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_nns(
                        self.old_ast.templates.expr_nns.get(oe).copied(),
                        self.new_ast.templates.expr_nns.get(ne).copied(),
                        depth + 1,
                    )
                );
                seq_check!(
                    acc,
                    self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
                );
                seq_check!(acc, self.same_opt_expr(ob, nb, depth + 1));
                match (
                    self.old_ast.templates.dependent_using_owner.get(oe).copied(),
                    self.new_ast.templates.dependent_using_owner.get(ne).copied(),
                ) {
                    (Some(oa), Some(na)) => seq_check!(acc, self.same_entity(oa, na, depth + 1)),
                    (None, None) => {}
                    _ => return SigCheck::SignatureChanged,
                }
                let old_found = self.old_ast.dependent_member_found(oe);
                let new_found = self.new_ast.dependent_member_found(ne);
                if !old_found.is_empty() || !new_found.is_empty() {
                    seq_check!(
                        acc,
                        self.same_entity_set_bijection(&old_found, &new_found, depth + 1)
                    );
                }
                acc
            }
            EK::CXXThisExpr => {
                SigCheck::from_bool(ox.this_is_implicit(oe) == nx.this_is_implicit(ne))
            }
            EK::IntegerLiteral => {
                let acc = self.same_type(on.ty(), nn.ty(), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                let val_res = match (ox.int_value(oe), nx.int_value(ne)) {
                    (Some(a), Some(b)) => SigCheck::from_bool(a == b),
                    (None, None) => match (ox.literal_const(oe), nx.literal_const(ne)) {
                        (Some(a), Some(b)) => self.same_const_value(a, b, depth + 1),
                        _ => SigCheck::SignatureChanged,
                    },
                    _ => SigCheck::SignatureChanged,
                };
                acc.combine(val_res)
            }
            EK::FloatingLiteral => {
                let acc = self.same_type(on.ty(), nn.ty(), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                match (ox.literal_const(oe), nx.literal_const(ne)) {
                    (Some(a), Some(b)) => acc.combine(self.same_const_value(a, b, depth + 1)),
                    _ => SigCheck::SignatureChanged,
                }
            }
            EK::CharacterLiteral => {
                if on.aux() != nn.aux() || on.a() != nn.a() {
                    return SigCheck::SignatureChanged;
                }
                self.same_type(on.ty(), nn.ty(), depth + 1)
            }
            EK::CXXBoolLiteralExpr => SigCheck::from_bool(ox.bool_value(oe) == nx.bool_value(ne)),
            EK::CXXNullPtrLiteralExpr
            | EK::GNUNullExpr
            | EK::ImplicitValueInitExpr
            | EK::CXXScalarValueInitExpr => self.same_type(on.ty(), nn.ty(), depth + 1),
            EK::StringLiteral => {
                let acc = self.same_type(on.ty(), nn.ty(), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                let (Some(sa), Some(sb)) = (
                    crate::ids::StringLitId::try_new(on.a()),
                    crate::ids::StringLitId::try_new(nn.a()),
                ) else {
                    return SigCheck::SignatureChanged;
                };
                acc.combine(SigCheck::from_bool(
                    self.old_ast.strings.get(sa) == self.new_ast.strings.get(sb),
                ))
            }
            EK::UnaryOperator => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                self.same_opt_expr(ExprId::from_raw(on.a()), ExprId::from_raw(nn.a()), depth + 1)
            }
            EK::ParenExpr | EK::PackExpansionExpr | EK::CXXNoexceptExpr => {
                self.same_opt_expr(ExprId::from_raw(on.a()), ExprId::from_raw(nn.a()), depth + 1)
            }
            EK::BinaryOperator
            | EK::ArraySubscriptExpr
            | EK::PackIndexingExpr
            | EK::CXXFoldExpr => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_opt_expr(
                    ExprId::from_raw(on.a()),
                    ExprId::from_raw(nn.a()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_expr(
                        ExprId::from_raw(on.b()),
                        ExprId::from_raw(nn.b()),
                        depth + 1,
                    )
                );
                acc
            }
            EK::CompoundAssignOperator => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_opt_expr(
                    ExprId::from_raw(on.a()),
                    ExprId::from_raw(nn.a()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_expr(
                        ox.compound_assign(oe).rhs,
                        nx.compound_assign(ne).rhs,
                        depth + 1,
                    )
                );
                acc
            }
            EK::ConditionalOperator => {
                let [ot, of_] = ox.cond_arms(oe);
                let [nt, nf_] = nx.cond_arms(ne);
                let mut acc = self.same_opt_expr(
                    ExprId::from_raw(on.a()),
                    ExprId::from_raw(nn.a()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr(ot, nt, depth + 1));
                seq_check!(acc, self.same_expr(of_, nf_, depth + 1));
                acc
            }
            EK::CallExpr | EK::CXXMemberCallExpr | EK::CXXOperatorCallExpr => {
                if on.kind() == EK::CXXOperatorCallExpr && on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_opt_expr(
                    ExprId::from_raw(on.a()),
                    ExprId::from_raw(nn.a()),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_expr_list(ListId::new(on.b()), ListId::new(nn.b()), depth + 1)
                );
                acc
            }
            EK::CXXRewrittenBinaryOperator => {
                let (oop, ow) = ox.rewritten_written(oe);
                let (nop, nw) = nx.rewritten_written(ne);
                if oop != nop {
                    return SigCheck::SignatureChanged;
                }
                self.same_expr_list(ow, nw, depth + 1)
            }
            EK::InitListExpr | EK::ParenListExpr | EK::BinaryConditionalOperator => {
                self.same_expr_list(ListId::new(on.a()), ListId::new(nn.a()), depth + 1)
            }
            EK::CStyleCastExpr
            | EK::CXXFunctionalCastExpr
            | EK::CXXStaticCastExpr
            | EK::CXXConstCastExpr
            | EK::CXXReinterpretCastExpr
            | EK::CXXDynamicCastExpr
            | EK::BuiltinBitCastExpr => {
                if on.aux() != nn.aux() || on.value_category() != nn.value_category() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_type(on.ty(), nn.ty(), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                );
                acc
            }
            EK::CXXUnresolvedConstructExpr => {
                if (on.aux() & 1) != (nn.aux() & 1) {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_type(
                    ox.unresolved_construct_type(oe),
                    nx.unresolved_construct_type(ne),
                    depth + 1,
                );
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_expr_list(ListId::new(on.a()), ListId::new(nn.a()), depth + 1)
                );
                acc
            }
            EK::CXXConstructExpr | EK::CXXTemporaryObjectExpr => {
                let mut acc = self.same_type(on.ty(), nn.ty(), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_entity(ox.constructor(oe), nx.constructor(ne), depth + 1)
                );
                seq_check!(
                    acc,
                    self.same_expr_list(ListId::new(on.b()), ListId::new(nn.b()), depth + 1)
                );
                acc
            }
            EK::UnaryExprOrTypeTraitExpr => {
                if on.aux() != nn.aux()
                    || on.has(ExprFlags::ARG_IS_TYPE) != nn.has(ExprFlags::ARG_IS_TYPE)
                {
                    return SigCheck::SignatureChanged;
                }
                if on.has(ExprFlags::ARG_IS_TYPE) {
                    self.same_opt_type(ox.trait_type_arg(oe), nx.trait_type_arg(ne), depth + 1)
                } else {
                    self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                }
            }
            EK::TypeTraitExpr => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                let oa: Vec<QualType> = self.old_ast.lists.iter(ox.type_trait_args(oe)).collect();
                let na: Vec<QualType> = self.new_ast.lists.iter(nx.type_trait_args(ne)).collect();
                if oa.len() != na.len() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = SigCheck::Equal;
                for (a, b) in oa.into_iter().zip(na) {
                    seq_check!(acc, self.same_type(a, b, depth + 1));
                }
                acc
            }
            EK::ArrayTypeTraitExpr => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc =
                    self.same_type(ox.array_trait_type(oe), nx.array_trait_type(ne), depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(
                    acc,
                    self.same_opt_expr(ox.array_trait(oe).dim, nx.array_trait(ne).dim, depth + 1,)
                );
                acc
            }
            EK::ExpressionTraitExpr => {
                if on.aux() != nn.aux() {
                    return SigCheck::SignatureChanged;
                }
                self.same_expr(
                    ox.expression_trait_operand(oe),
                    nx.expression_trait_operand(ne),
                    depth + 1,
                )
            }
            EK::SizeOfPackExpr => match (DeclId::from_raw(on.a()), DeclId::from_raw(nn.a())) {
                (Some(a), Some(b)) => self.same_entity(a, b, depth + 1),
                _ => SigCheck::SignatureChanged,
            },
            EK::CXXTypeidExpr => match (ox.typeid_operand(oe), nx.typeid_operand(ne)) {
                (TypeidOperand::Type(a), TypeidOperand::Type(b)) => self.same_type(a, b, depth + 1),
                (TypeidOperand::Expr(a), TypeidOperand::Expr(b)) => self.same_expr(a, b, depth + 1),
                _ => SigCheck::SignatureChanged,
            },
            EK::RequiresExpr => {
                let (Some(or), Some(nr)) =
                    (self.old_ast.requires_of(oe), self.new_ast.requires_of(ne))
                else {
                    return SigCheck::SignatureChanged;
                };
                let op: Vec<DeclId> = self.old_ast.lists.iter(or.params).collect();
                let np: Vec<DeclId> = self.new_ast.lists.iter(nr.params).collect();
                if op.len() != np.len() {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = SigCheck::Equal;
                match (ox.requires_levels(oe), nx.requires_levels(ne)) {
                    (None, None) => {}
                    (Some(a), Some(b)) => {
                        let av: Vec<DeclId> = self.old_ast.lists.iter(a.locals).collect();
                        let bv: Vec<DeclId> = self.new_ast.lists.iter(b.locals).collect();
                        if a.pack != b.pack || av.len() != bv.len() {
                            return SigCheck::SignatureChanged;
                        }
                        seq_check!(acc, self.same_arg_list(a.args, b.args, depth + 1));
                        for (&a, &b) in av.iter().zip(&bv) {
                            seq_check!(acc, self.same_entity(a, b, depth + 1));
                        }
                    }
                    _ => return SigCheck::SignatureChanged,
                }
                let saved_len = self.active_pairs.len();
                for (&a, &b) in op.iter().zip(&np) {
                    let step = self.same_opt_type(
                        self.old_ast.decls.get(a).ty(),
                        self.new_ast.decls.get(b).ty(),
                        depth + 1,
                    );
                    acc = acc.combine(step);
                    if acc == SigCheck::SignatureChanged {
                        self.active_pairs.truncate(saved_len);
                        return SigCheck::SignatureChanged;
                    }
                    self.active_pairs.push((a, b));
                }
                let oreqs = self.old_ast.templates.requirements(or);
                let nreqs = self.new_ast.templates.requirements(nr);
                if oreqs.len() != nreqs.len() {
                    self.active_pairs.truncate(saved_len);
                    return SigCheck::SignatureChanged;
                }
                for (a, b) in oreqs.iter().zip(nreqs) {
                    let step = match (*a, *b) {
                        (Requirement::Simple(ea), Requirement::Simple(eb))
                        | (Requirement::Nested(ea), Requirement::Nested(eb)) => {
                            self.same_expr(ea, eb, depth + 1)
                        }
                        (Requirement::Type(ta, _), Requirement::Type(tb, _)) => {
                            self.same_type(ta, tb, depth + 1)
                        }
                        (
                            Requirement::Compound { expr: ea, noexcept: na, constraint: ca },
                            Requirement::Compound { expr: eb, noexcept: nb, constraint: cb },
                        ) => {
                            if na.is_some() == nb.is_some() {
                                let r1 = self.same_expr(ea, eb, depth + 1);
                                if r1 == SigCheck::SignatureChanged {
                                    SigCheck::SignatureChanged
                                } else {
                                    r1.combine(self.same_opt_expr(ca, cb, depth + 1))
                                }
                            } else {
                                SigCheck::SignatureChanged
                            }
                        }
                        _ => SigCheck::SignatureChanged,
                    };
                    acc = acc.combine(step);
                    if acc == SigCheck::SignatureChanged {
                        break;
                    }
                }
                self.active_pairs.truncate(saved_len);
                acc
            }
            EK::CXXPseudoDestructorExpr => {
                let (o_obj, o_arrow, o_ty) = ox.pseudo_destructor(oe);
                let (n_obj, n_arrow, n_ty) = nx.pseudo_destructor(ne);
                if o_arrow != n_arrow
                    || ox.pseudo_destructor_qualified(oe) != nx.pseudo_destructor_qualified(ne)
                {
                    return SigCheck::SignatureChanged;
                }
                let mut acc = self.same_type(o_ty, n_ty, depth + 1);
                if acc == SigCheck::SignatureChanged {
                    return SigCheck::SignatureChanged;
                }
                seq_check!(acc, self.same_expr(o_obj, n_obj, depth + 1));
                acc
            }
            // Exhaustive deny list of uncertifiable expression kinds (zero wildcard
            // arms so any future ExprKind variant forces an explicit decision).
            EK::UserDefinedLiteral
            | EK::ImaginaryLiteral
            | EK::EmbedExpr
            | EK::PredefinedExpr
            | EK::SourceLocExpr
            | EK::UnresolvedMemberExpr
            | EK::SubstNonTypeTemplateParmExpr
            | EK::SubstNonTypeTemplateParmPackExpr
            | EK::FunctionParmPackExpr
            | EK::ImplicitCastExpr
            | EK::DesignatedInitExpr
            | EK::CXXInheritedCtorInitExpr
            | EK::CXXDefaultArgExpr
            | EK::CXXDefaultInitExpr
            | EK::CXXParenListInitExpr
            | EK::ArrayInitLoopExpr
            | EK::ArrayInitIndexExpr
            | EK::CXXStdInitializerListExpr
            | EK::CompoundLiteralExpr
            | EK::NoInitExpr
            | EK::DesignatedInitUpdateExpr
            | EK::MaterializeTemporaryExpr
            | EK::CXXBindTemporaryExpr
            | EK::ExprWithCleanups
            | EK::OpaqueValueExpr
            | EK::CXXNewExpr
            | EK::CXXDeleteExpr
            | EK::CXXThrowExpr
            | EK::OffsetOfExpr
            | EK::LambdaExpr
            | EK::CoawaitExpr
            | EK::DependentCoawaitExpr
            | EK::CoyieldExpr
            | EK::ConstantExpr
            | EK::StmtExpr
            | EK::AddrLabelExpr
            | EK::ChooseExpr
            | EK::VAArgExpr
            | EK::AtomicExpr
            | EK::ShuffleVectorExpr
            | EK::ConvertVectorExpr
            | EK::ExtVectorElementExpr
            | EK::CXXReflectExpr
            | EK::CXXSpliceExpr
            | EK::RecoveryExpr
            | EK::CXXExpansionSelectExpr
            | EK::PseudoObjectExpr
            | EK::GenericSelectionExpr
            | EK::IntegerPackExpr => SigCheck::ReferentUnmapped,
        }
    }

    /// Rule `R-record`: structural class layout stability check for a complete
    /// record definition pair `(old_rec, new_rec)`.
    #[allow(clippy::too_many_lines)]
    fn record_layout_stable(
        &mut self,
        old_rec: DeclId,
        new_rec: DeclId,
        depth: u32,
    ) -> Result<(), Option<DeclId>> {
        const LAYOUT_DEFN_MASK: u64 = DefinitionBits::POLYMORPHIC.bits()
            | DefinitionBits::EMPTY.bits()
            | DefinitionBits::HAS_VIRTUAL_BASES.bits();
        if depth > MAX_DEPTH {
            return Err(Some(old_rec));
        }
        if self.old_ast.definition(old_rec) != Some(old_rec)
            || self.new_ast.definition(new_rec) != Some(new_rec)
        {
            return Err(Some(old_rec));
        }
        let (Some(or), Some(nr)) =
            (self.old_ast.decls.record(old_rec), self.new_ast.decls.record(new_rec))
        else {
            return Err(Some(old_rec));
        };
        if or.tag != nr.tag
            || (or.defn.bits() & LAYOUT_DEFN_MASK) != (nr.defn.bits() & LAYOUT_DEFN_MASK)
            || record_layout_pod_bits(self.old_ast, old_rec)
                != record_layout_pod_bits(self.new_ast, new_rec)
            || self.old_ast.decls.cold.record_pack.get(old_rec)
                != self.new_ast.decls.cold.record_pack.get(new_rec)
            || self.old_ast.is_ms_struct(old_rec) != self.new_ast.is_ms_struct(new_rec)
        {
            return Err(Some(old_rec));
        }
        if !self.same_layout_attrs(old_rec, new_rec, depth + 1) {
            return Err(Some(old_rec));
        }

        // Base classes must correspond 1-to-1 in order with matching virtuality
        // and layout-stable base types.
        let old_bases: Vec<_> = self.old_ast.decls.bases(old_rec, &self.old_ast.lists).collect();
        let new_bases: Vec<_> = self.new_ast.decls.bases(new_rec, &self.new_ast.lists).collect();
        if old_bases.len() != new_bases.len() {
            return Err(Some(old_rec));
        }
        for (ob, nb) in old_bases.iter().zip(&new_bases) {
            if ob.is_virtual != nb.is_virtual || ob.pack_expansion != nb.pack_expansion {
                return Err(self.blame_for_storage_type(ob.ty).or(Some(old_rec)));
            }
            if !ob.pack_expansion {
                self.storage_type_layout_stable(ob.ty, nb.ty, depth + 1)?;
            }
        }

        // Non-static data members (`Field`) must correspond 1-to-1 in order
        // with identical layout-affecting properties (matching
        // `kiln_abi::layout::props`: name presence, access, layout attrs,
        // flags/DMI presence, bit-width, and storage-type layout stability).
        // Checking layout properties directly (rather than requiring `r_get(of)`
        // for every field) keeps `R-record` strictly about storage layout so
        // macro-expanded fields (e.g. `__WINT_TYPE__ __wch` in `__mbstate_t`)
        // and pointer fields to unmapped classes (e.g. `error_category*` in
        // `std::error_code`) do not falsely evict an otherwise layout-stable
        // record on a no-op edit (MED-3).
        let old_fields: Vec<DeclId> = self
            .old_ast
            .members(old_rec)
            .filter(|&m| self.old_ast.decls.get(m).kind() == DeclKind::Field)
            .collect();
        let new_fields: Vec<DeclId> = self
            .new_ast
            .members(new_rec)
            .filter(|&m| self.new_ast.decls.get(m).kind() == DeclKind::Field)
            .collect();
        if old_fields.len() != new_fields.len() {
            return Err(Some(old_rec));
        }
        for (&of, &nf) in old_fields.iter().zip(&new_fields) {
            let on = self.old_ast.decls.get(of);
            let nn = self.new_ast.decls.get(nf);
            let Some(ot) = on.ty() else {
                return Err(Some(of));
            };
            let Some(nt) = nn.ty() else {
                return Err(Some(of));
            };
            if on.name().is_empty() != nn.name().is_empty()
                || on.misc().access() != nn.misc().access()
            {
                return Err(Some(of));
            }
            if !self.same_layout_attrs(of, nf, depth + 1) {
                return Err(Some(of));
            }
            if let (Some(ofd), Some(nfd)) =
                (self.old_ast.decls.field(of), self.new_ast.decls.field(nf))
            {
                if ofd.flags != nfd.flags || ofd.init.is_some() != nfd.init.is_some() {
                    return Err(Some(of));
                }
                match (ofd.bit_width, nfd.bit_width) {
                    (None, None) => {}
                    (Some(ow), Some(nw)) => {
                        if !self.same_align_expr(ow, nw, depth + 1) {
                            return Err(Some(of));
                        }
                    }
                    _ => return Err(Some(of)),
                }
            }
            self.storage_type_layout_stable(ot, nt, depth + 1)?;
        }
        Ok(())
    }

    /// Checks whether a storage-occupying type pair `(old_ty, new_ty)` (a
    /// by-value field through arrays/atomic/complex/vector, a base class, or
    /// an `alignas(T)` type) has stable layout under `R`.
    ///
    /// Walks the layout-relevant sugar chain (`Ast::layout_desugar_once`,
    /// matching `kiln_abi::Layouter::type_info`) at every structural level
    /// BEFORE canonicalizing, comparing layout-affecting attributes on every
    /// typedef/alias node along the chain structurally via `same_layout_attrs`
    /// without requiring intermediate typedef `DeclId`s to be mapped. Never
    /// peels pointers or references into pointee storage (though an aligned
    /// typedef wrapping a pointer/reference IS checked at the outer level).
    #[allow(clippy::too_many_lines, reason = "exhaustive layout-sugar and storage-type walker")]
    fn storage_type_layout_stable(
        &mut self,
        mut old_ty: QualType,
        mut new_ty: QualType,
        depth: u32,
    ) -> Result<(), Option<DeclId>> {
        if depth > MAX_DEPTH {
            return Err(None);
        }
        for _ in 0..64 {
            let (o_base, o_tdefs) = peel_layout_sugar(self.old_ast, old_ty);
            let (n_base, n_tdefs) = peel_layout_sugar(self.new_ast, new_ty);
            if o_tdefs.len() != n_tdefs.len() {
                return Err(o_tdefs.first().copied());
            }
            for (&od, &nd) in o_tdefs.iter().zip(&n_tdefs) {
                if !self.same_layout_attrs(od, nd, depth + 1) {
                    return Err(Some(od));
                }
            }
            match (self.old_ast.types.view(o_base.ty()), self.new_ast.types.view(n_base.ty())) {
                (TypeView::ConstantArray(oa), TypeView::ConstantArray(na)) => {
                    if oa.size != na.size {
                        return Err(self.blame_for_storage_type(oa.elem));
                    }
                    old_ty = oa.elem;
                    new_ty = na.elem;
                }
                (
                    TypeView::QualifiedArray { base: ob, .. },
                    TypeView::QualifiedArray { base: nb, .. },
                ) => {
                    old_ty = QualType::unqual(ob);
                    new_ty = QualType::unqual(nb);
                }
                (TypeView::IncompleteArray(oe), TypeView::IncompleteArray(ne))
                | (TypeView::Complex(oe), TypeView::Complex(ne))
                | (TypeView::Atomic(oe), TypeView::Atomic(ne)) => {
                    old_ty = oe;
                    new_ty = ne;
                }
                (
                    TypeView::Vector { elem: oe, count: oc, kind: ok, .. },
                    TypeView::Vector { elem: ne, count: nc, kind: nk, .. },
                ) => {
                    if oc != nc || ok != nk {
                        return Err(self.blame_for_storage_type(oe));
                    }
                    old_ty = oe;
                    new_ty = ne;
                }
                (TypeView::Record(or_id), TypeView::Record(nr_id)) => {
                    let (Some(o_def), Some(n_def)) =
                        (self.old_ast.definition(or_id), self.new_ast.definition(nr_id))
                    else {
                        return Err(Some(or_id));
                    };
                    if self.r_get(o_def) == Some(n_def) {
                        return Ok(());
                    }
                    if is_synthesized_decl(self.old_ast, o_def)
                        && is_synthesized_decl(self.new_ast, n_def)
                    {
                        return self.record_layout_stable(o_def, n_def, depth + 1);
                    }
                    return Err(Some(o_def));
                }
                (TypeView::Enum(oe_id), TypeView::Enum(ne_id)) => {
                    let o_first = self.old_ast.first(oe_id);
                    let n_first = self.new_ast.first(ne_id);
                    let o_edef = self.old_ast.definition(o_first).unwrap_or(o_first);
                    let n_edef = self.new_ast.definition(n_first).unwrap_or(n_first);
                    let o_int = [o_edef, o_first]
                        .into_iter()
                        .find_map(|e| self.old_ast.decls.enumeration(e).and_then(|x| x.int_type));
                    let n_int = [n_edef, n_first]
                        .into_iter()
                        .find_map(|e| self.new_ast.decls.enumeration(e).and_then(|x| x.int_type));
                    if self.opt_storage_type_layout_stable(o_int, n_int, depth + 1).is_err() {
                        return Err(Some(o_edef));
                    }
                    if !self.same_layout_attrs(o_edef, n_edef, depth + 1) {
                        return Err(Some(o_edef));
                    }
                    return Ok(());
                }
                (TypeView::Pointer(_), TypeView::Pointer(_))
                | (TypeView::LValueRef(_), TypeView::LValueRef(_))
                | (TypeView::RValueRef(_), TypeView::RValueRef(_))
                | (TypeView::MemberPointer { .. }, TypeView::MemberPointer { .. }) => {
                    // Outer typedef sugar on the pointer/reference itself was
                    // already checked above; pointers and references do NOT
                    // occupy the pointee's storage.
                    return Ok(());
                }
                _ => {
                    if self.same_type(o_base, n_base, depth + 1) != SigCheck::Equal {
                        return Err(None);
                    }
                    return Ok(());
                }
            }
        }
        Err(None)
    }

    /// Compares two optional storage types via [`Self::storage_type_layout_stable`].
    fn opt_storage_type_layout_stable(
        &mut self,
        old_ty: Option<QualType>,
        new_ty: Option<QualType>,
        depth: u32,
    ) -> Result<(), Option<DeclId>> {
        match (old_ty, new_ty) {
            (Some(ot), Some(nt)) => self.storage_type_layout_stable(ot, nt, depth),
            (None, None) => Ok(()),
            (Some(ot), None) => Err(self.blame_for_storage_type(ot)),
            (None, Some(_)) => Err(None),
        }
    }

    /// Best-effort attribution blame when a field/base fails `R-record`:
    /// checks layout-attributed typedef sugar first, then peels arrays (never
    /// pointers/references) to find a record or enum definition in `P`.
    fn blame_for_storage_type(&self, mut ty: QualType) -> Option<DeclId> {
        for _ in 0..64 {
            let (base, tdefs) = peel_layout_sugar(self.old_ast, ty);
            if let Some(&td) = tdefs.first() {
                return Some(td);
            }
            match self.old_ast.types.view(base.ty()) {
                TypeView::ConstantArray(a) => ty = a.elem,
                TypeView::QualifiedArray { base, .. } => ty = QualType::unqual(base),
                TypeView::IncompleteArray(e) | TypeView::Complex(e) | TypeView::Atomic(e) => {
                    ty = e;
                }
                TypeView::Vector { elem, .. } => ty = elem,
                TypeView::Record(r) => return Some(self.old_ast.definition(r).unwrap_or(r)),
                TypeView::Enum(e) => return Some(self.old_ast.definition(e).unwrap_or(e)),
                _ => return None,
            }
        }
        None
    }

    /// Evaluates or structurally compares two alignment/bit-width expressions,
    /// matching `kiln_abi::layout::props::eval_int` for constant integer
    /// expressions and falling back to `same_expr` for dependent expressions.
    fn same_align_expr(&mut self, oe: ExprId, ne: ExprId, depth: u32) -> bool {
        match (eval_align_int(self.old_ast, oe), eval_align_int(self.new_ast, ne)) {
            (Some(ov), Some(nv)) => ov == nv,
            (None, None) => self.same_expr(oe, ne, depth + 1) == SigCheck::Equal,
            _ => false,
        }
    }

    /// Compares layout-affecting attributes on two declarations (`ALIGNED`
    /// including `DeclArena::cold.alignment` across `self_and_prev`, plus
    /// `PACKED`, `MS_STRUCT`, `GCC_STRUCT`, `NO_UNIQUE_ADDRESS`, `TRIVIAL_ABI`,
    /// `TRANSPARENT_UNION` matching `kiln_abi::layout::props`).
    fn same_layout_attrs(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        const FLAG_KINDS: [AttrKind; 6] = [
            AttrKind::PACKED,
            AttrKind::MS_STRUCT,
            AttrKind::GCC_STRUCT,
            AttrKind::NO_UNIQUE_ADDRESS,
            AttrKind::TRIVIAL_ABI,
            AttrKind::TRANSPARENT_UNION,
        ];

        // 1. `ALIGNED` attributes and `cold.alignment` across `self_and_prev`
        //    (matching `kiln_abi::layout::props::max_align_attr`).
        let old_aligned = collect_aligned_attrs(self.old_ast, old_d);
        let new_aligned = collect_aligned_attrs(self.new_ast, new_d);
        if old_aligned.len() != new_aligned.len() {
            return false;
        }
        for (oa, na) in old_aligned.iter().zip(&new_aligned) {
            match (QualType::from_raw(oa.b), QualType::from_raw(na.b)) {
                (Some(ot), Some(nt)) => {
                    if self.storage_type_layout_stable(ot, nt, depth + 1).is_err() {
                        return false;
                    }
                }
                (None, None) => {}
                _ => return false,
            }
            match (ExprId::from_raw(oa.a), ExprId::from_raw(na.a)) {
                (Some(oe), Some(ne)) => {
                    if !self.same_align_expr(oe, ne, depth + 1) {
                        return false;
                    }
                }
                (None, None) => {}
                _ => return false,
            }
        }
        let old_cold: Vec<ExprId> = self
            .old_ast
            .self_and_prev(old_d)
            .filter_map(|r| self.old_ast.decls.cold.alignment.get(r).copied())
            .collect();
        let new_cold: Vec<ExprId> = self
            .new_ast
            .self_and_prev(new_d)
            .filter_map(|r| self.new_ast.decls.cold.alignment.get(r).copied())
            .collect();
        if old_cold.len() != new_cold.len() {
            return false;
        }
        for (&oe, &ne) in old_cold.iter().zip(&new_cold) {
            if !self.same_align_expr(oe, ne, depth + 1) {
                return false;
            }
        }

        // 2. Boolean layout-affecting attribute flags (`PACKED`, etc.).
        //    For records and enums, `kiln_abi::layout::props::has_attr` merges
        //    across `redecls_of`; for fields/typedefs, `self_and_prev` suffices.
        let is_tag = matches!(
            self.old_ast.decls.get(old_d).kind(),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::Enum
        );
        for kind in FLAG_KINDS {
            let old_has = decl_has_attr_kind(self.old_ast, old_d, kind, is_tag);
            let new_has = decl_has_attr_kind(self.new_ast, new_d, kind, is_tag);
            if old_has != new_has {
                return false;
            }
        }
        true
    }
}

const ALL_LAYOUT_ATTR_KINDS: [AttrKind; 7] = [
    AttrKind::ALIGNED,
    AttrKind::PACKED,
    AttrKind::MS_STRUCT,
    AttrKind::GCC_STRUCT,
    AttrKind::NO_UNIQUE_ADDRESS,
    AttrKind::TRIVIAL_ABI,
    AttrKind::TRANSPARENT_UNION,
];

/// Summarizes member-level POD/dynamic bits read by `kiln_abi::layout::props`
/// (`has_virtual_fn`, user-provided constructors/destructors/copy-assignment,
/// and lambda closure status) so `R-record` catches any change to vptr or
/// POD-for-layout tail-padding eligibility even on synthesized records.
fn record_layout_pod_bits(ast: &Ast, def: DeclId) -> u8 {
    use crate::decl::Defaulted;
    let mut bits = u8::from(ast.closure_lambda(def).is_some());
    for m in ast.members(def) {
        let node = ast.decls.get(m);
        if ast.decls.function(m).is_some_and(|f| f.spec.is_virtual() || f.spec.is_pure()) {
            bits |= 1 << 1;
        }
        let user = !node.has(DeclFlags::IMPLICIT);
        if user {
            match node.kind() {
                DeclKind::CXXConstructor | DeclKind::CXXDestructor => {
                    if ast.decls.function(m).is_some_and(|f| {
                        !f.spec.is_deleted() && f.spec.defaulted() == Defaulted::No
                    }) {
                        bits |= 1 << 2;
                    }
                }
                DeclKind::CXXMethod => {
                    if ast.decls.function(m).is_some_and(|f| {
                        !f.spec.is_deleted() && f.spec.defaulted() == Defaulted::No
                    }) {
                        bits |= 1 << 3;
                    }
                }
                _ => {}
            }
        }
    }
    bits
}

fn collect_aligned_attrs(ast: &Ast, d: DeclId) -> Vec<AttrNode> {
    let mut out = Vec::new();
    for r in ast.self_and_prev(d) {
        if !ast.decls.get(r).has(DeclFlags::HAS_ATTRS) {
            continue;
        }
        for id in ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)) {
            let node = *ast.attrs.get(id);
            if node.kind == AttrKind::ALIGNED {
                out.push(node);
            }
        }
    }
    out
}

fn decl_has_attr_kind(ast: &Ast, d: DeclId, kind: AttrKind, across_all_redecls: bool) -> bool {
    let mut check = |r: DeclId| {
        ast.decls.get(r).has(DeclFlags::HAS_ATTRS)
            && ast
                .lists
                .iter::<AttrId>(ast.attrs.of_decl(r))
                .any(|id| ast.attrs.get(id).kind == kind)
    };
    if across_all_redecls {
        ast.redecls_of(d).any(&mut check)
    } else {
        ast.self_and_prev(d).any(&mut check)
    }
}

fn decl_has_any_layout_attr(ast: &Ast, d: DeclId) -> bool {
    ast.self_and_prev(d).any(|r| {
        ast.decls.cold.alignment.get(r).is_some()
            || (ast.decls.get(r).has(DeclFlags::HAS_ATTRS)
                && ast
                    .lists
                    .iter::<AttrId>(ast.attrs.of_decl(r))
                    .any(|id| ALL_LAYOUT_ATTR_KINDS.contains(&ast.attrs.get(id).kind)))
    })
}

/// Peels layout-relevant top-level type sugar matching
/// `kiln_abi::Layouter::type_info` (`Typedef`, `ExtQual`, and
/// `Ast::layout_desugar_once`), collecting every `Typedef`/`TypeAlias`
/// declaration along the sugar chain that carries any layout-affecting
/// attribute. Stops at structural/leaf types without canonicalizing their
/// inner element types.
fn peel_layout_sugar(ast: &Ast, mut q: QualType) -> (QualType, Vec<DeclId>) {
    let mut attributed_typedefs = Vec::new();
    for _ in 0..64 {
        match ast.types.view(q.ty()) {
            TypeView::Typedef { decl, underlying } => {
                if decl_has_any_layout_attr(ast, decl) {
                    attributed_typedefs.push(decl);
                }
                q = QualType::new(underlying.ty(), underlying.quals_bits() | q.quals_bits());
            }
            TypeView::ExtQual { base, .. } => {
                q = base;
            }
            TypeView::Builtin(_)
            | TypeView::BitInt { .. }
            | TypeView::Pointer(_)
            | TypeView::LValueRef(_)
            | TypeView::RValueRef(_)
            | TypeView::MemberPointer { .. }
            | TypeView::ConstantArray(_)
            | TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
            | TypeView::DependentSizedArray { .. }
            | TypeView::QualifiedArray { .. }
            | TypeView::Record(_)
            | TypeView::Enum(_)
            | TypeView::Complex(_)
            | TypeView::Atomic(_)
            | TypeView::Vector { .. }
            | TypeView::Function(_)
            | TypeView::Invalid => break,
            _ => {
                let next = ast.layout_desugar_once(q);
                if next.ty() == q.ty() {
                    break;
                }
                q = next;
            }
        }
    }
    (q, attributed_typedefs)
}

/// Evaluates a sema-checked constant integer expression (mirroring
/// `kiln_abi::layout::props::eval_int`).
fn eval_align_int(ast: &Ast, mut e: ExprId) -> Option<u128> {
    let const_int = |v: ConstValueId| match ast.consts.scalar(v)? {
        Scalar::Int { bits, .. } => bits.to_u128(),
        Scalar::Bool { value, .. } => Some(u128::from(value)),
        _ => None,
    };
    for _ in 0..64 {
        let kind = ast.exprs.get(e).kind();
        match kind {
            EK::ConstantExpr => {
                if let Some(v) = ast.exprs.constant_value(e) {
                    return const_int(v);
                }
                e = ast.exprs.operand(e);
            }
            EK::IntegerLiteral => {
                return match ast.exprs.int_value(e) {
                    Some(v) => Some(u128::from(v)),
                    None => ast.exprs.literal_const(e).and_then(const_int),
                };
            }
            EK::ParenExpr => e = ast.exprs.operand(e),
            k if k.is_cast() => e = ast.exprs.operand(e),
            _ => return None,
        }
    }
    None
}
