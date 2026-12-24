//! The canonical expression profiler (spec/types.md §7.2): the word
//! sequence [`super::TypeContext::profile`] interns.
//!
//! Modelled on clang's `StmtProfiler` with `Canonical = true`. Two
//! expressions are *equivalent* ([temp.over.link]/5) iff their profiles are
//! equal; "functionally equivalent but not equivalent" expressions are
//! ill-formed, no diagnostic required, and get different profiles.
//!
//! The encoding is prefix-free: every node starts with a tag word (its kind
//! plus a per-kind detail such as the operator, never 0), followed by a
//! fixed per-kind layout; lists carry a length prefix and an absent
//! optional operand is the word [`NONE`]. Rules:
//! - Types are their canonical `QualType`; nested-name-specifiers,
//!   template-argument lists and template names are their canonical
//!   (hash-consed) ids, which already embed the profiles of the
//!   expressions inside them.
//! - Template parameters are `(depth, index, pack)` (plus the canonical
//!   type for a non-type parameter, a placeholder's type-constraint
//!   ignored); function parameters are
//!   `(index, pack, canonical type)` like the Itanium mangling; every
//!   other declaration is its first declaration.
//! - Unresolved names are `(qualifier, name, template args)`; the
//!   declarations lookup found are not part of the profile.
//! - `ImplicitCastExpr`, `ConstantExpr`, `MaterializeTemporaryExpr`,
//!   `CXXBindTemporaryExpr` and `ExprWithCleanups` are transparent;
//!   `SubstNonTypeTemplateParmExpr` profiles as its replacement;
//!   parentheses are kept.
//! - Literals are their value and canonical type (not their spelling).
//! - Kinds with no equivalence rule (lambdas, statement-expressions,
//!   recovery expressions, coroutine operators, ...) are
//!   *unique*: `[tag | UNIQUE, expr id]`, equal only to themselves. The
//!   match below is exhaustive so a new `ExprKind` must pick a rule.
//!
//! The walk uses an explicit work stack (no recursion), so deeply nested
//! expressions cannot overflow the native stack.

use super::kinds::TypeFlags;
use crate::ast::Ast;
use crate::decl::{DeclKind, ParamData};
use crate::expr::{ExprDeps, ExprFlags, ExprKind as K, TypeidOperand};
use crate::ids::{
    ArgListId, DeclId, ExprId, ListId, NnsId, ProfileId, QualType, RawId, TemplateNameId,
};
use crate::names::DeclNameView;
use crate::templates::Requirement;
use crate::types::{
    ArgView, ExcSpec, ExprOperand, Nns, NoexceptValue, TagKeyword, TemplateName, TypeOfOperand,
    TypeView,
};
use kiln_source::symbol::Symbol;

/// An absent optional operand.
const NONE: u32 = 0;
/// Opens explicit template arguments profiled one by one
/// ([`Ast::push_args`]); no argument list id reaches it.
const ARGS_EXPR: u32 = u32::MAX;
/// Marks a tag word of a unique (never-equivalent) expression.
const UNIQUE: u32 = 0xFF00_0000;
/// Distinguishes profiles with the same words and different dependence
/// ([`Ast::profile_expr_with`]); no tag word has this high byte.
const BY_ADDRESS: u32 = 0xFE00_0000;

// Declaration encodings (after a node's tag word).
const D_TEMPLATE_PARM: u32 = 1;
const D_NTTP: u32 = 2;
const D_PARM: u32 = 3;
const D_DECL: u32 = 4;
/// A postcondition's result name: one per assertion, so it compares by
/// kind alone ([dcl.contract.func]/5, spec/contracts.md §5).
const D_RESULT_NAME: u32 = 5;

// Requirement encodings inside a `RequiresExpr`.
const R_SIMPLE: u32 = 1;
const R_TYPE: u32 = 2;
const R_COMPOUND: u32 = 3;
const R_NESTED: u32 = 4;

/// A read-only template-parameter depth shift for equivalence checks
/// (WP-5193): levels `< target` stay unchanged, levels in `target..source`
/// depend on an enclosing template and fail matching, and levels `>= source`
/// shift down by `source - target`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DepthShift {
    /// Target depth (levels strictly below this stay unchanged).
    pub target: u16,
    /// Source depth (levels `>= source` shift down to `target + (d - source)`).
    pub source: u16,
}

impl DepthShift {
    /// Identity shift (no level shifts; no level rejected).
    pub const NONE: Self = Self { target: 0, source: 0 };

    /// Creates a shift from `source` down to `target`.
    pub const fn new(target: u16, source: u16) -> Self {
        Self { target, source }
    }

    /// Whether `source > target` (an actual shift is active).
    #[inline]
    pub const fn is_active(self) -> bool {
        self.source > self.target
    }

    /// Maps template depth `d`, returning `None` if `d` falls in the
    /// rejected enclosing-template range `self.target..self.source`.
    #[inline]
    pub const fn map_depth(self, d: u32) -> Option<u32> {
        let target = self.target as u32;
        let source = self.source as u32;
        if source <= target || d < target {
            Some(d)
        } else if d < source {
            None
        } else {
            Some(d - (source - target))
        }
    }
}

/// One pending item of the profile walk.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Work {
    /// Profile this expression.
    Expr(ExprId),
    /// Profile this optional expression ([`NONE`] when absent).
    Opt(Option<ExprId>),
    /// Emit this word.
    Word(u32),
    /// Profile this canonicalized type under a depth shift.
    Type(QualType),
    /// Profile this optional canonicalized type under a depth shift.
    OptType(Option<QualType>),
    /// Profile this canonicalized type already at `target` depth (no shift).
    TargetType(QualType),
    /// Restore `ProfileWalk::mode` after profiling a `TargetType` subtree.
    RestoreMode(Option<DepthShift>),
    /// Profile this template argument list under a depth shift.
    Args(Option<ArgListId>),
    /// Profile this nested-name-specifier under a depth shift.
    Nns(Option<NnsId>),
    /// Profile this template name under a depth shift.
    TemplateName(TemplateNameId),
}

/// Optional read-only remapping overlay applied during shifted equivalence
/// comparison ([`Ast::exprs_equivalent_shifted_remapped_in`]; WP-5193):
/// - `decls`: maps pattern declarations (e.g. an enclosing class template's
///   member `S<T>::ok`) to their instantiated counterparts (`S<int>::ok`).
/// - `parms`: maps pattern function parameters (`ParmVar`) to their
///   already-substituted types.
#[derive(Clone, Copy, Default, Debug)]
pub struct ProfileRemap<'a> {
    /// `(pattern_decl, instantiated_decl)` pairs.
    pub decls: &'a [(DeclId, DeclId)],
    /// `(pattern_parm_var, substituted_type)` pairs.
    pub parms: &'a [(DeclId, QualType)],
}

impl ProfileRemap<'_> {
    /// Empty remapping (no substitutions).
    pub const NONE: ProfileRemap<'static> = ProfileRemap { decls: &[], parms: &[] };

    /// True if no declaration or parameter remappings are present.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.decls.is_empty() && self.parms.is_empty()
    }
}

/// Mutable buffers and mode for one profile walk.
struct ProfileWalk<'a> {
    out: &'a mut Vec<u32>,
    stack: &'a mut Vec<Work>,
    mode: Option<DepthShift>,
    remap: ProfileRemap<'a>,
    remap_decls_active: bool,
    failed: bool,
}

/// Reusable buffers for [`Ast::profile_expr`] (kept on the
/// `TypeContext` so profiling allocates only while the buffers grow).
#[derive(Debug, Default)]
pub(crate) struct ProfileScratch {
    words: Vec<u32>,
    stack: Vec<Work>,
}

/// Reusable buffers for [`Ast::exprs_equivalent_in`]: the two profiles
/// and the walk stack, so a caller that compares often allocates only
/// while they grow.
#[derive(Debug, Default)]
pub struct EquivScratch {
    a: Vec<u32>,
    b: Vec<u32>,
    stack: Vec<Work>,
}

/// The tag word of a node of kind `k` with per-kind detail `extra`
/// (< 2^16).
fn tag(k: K, extra: u32) -> u32 {
    debug_assert!(extra < 1 << 16, "profile tag detail {extra} of {k:?} too wide");
    (k as u32 + 1) | (extra << 8)
}

/// The type flags a profile records for an expression with dependence
/// `deps` (spec/types.md §7.2).
pub fn deps_type_flags(deps: ExprDeps) -> TypeFlags {
    let mut f = TypeFlags::NONE;
    if deps.intersects(ExprDeps::TYPE.with(ExprDeps::VALUE)) {
        f |= TypeFlags::DEPENDENT_INSTANTIATION;
    }
    if deps.contains(ExprDeps::INSTANTIATION) {
        f |= TypeFlags::INSTANTIATION_DEPENDENT;
    }
    if deps.contains(ExprDeps::UNEXPANDED_PACK) {
        f |= TypeFlags::UNEXPANDED_PACK;
    }
    f
}

impl Ast {
    /// The canonical profile of expression `e` (spec/types.md §7.2):
    /// equal for equivalent expressions ([temp.over.link]/5). The profile
    /// records `e` as its first expression (when new) and the type flags
    /// of `e`'s dependence.
    pub fn profile_expr(&mut self, e: ExprId) -> ProfileId {
        let flags = deps_type_flags(self.exprs.get(e).deps());
        self.profile_expr_with(e, flags)
    }

    /// [`Ast::profile_expr`] recording `flags` instead of the flags of
    /// `e`'s dependence.
    pub fn profile_expr_with(&mut self, e: ExprId, flags: TypeFlags) -> ProfileId {
        let mut s = std::mem::take(&mut self.types.profile_scratch);
        s.words.clear();
        self.profile_walk(e, &mut s.words, &mut s.stack);
        let mut p = self.types.profile(&s.words, e, flags);
        // The same words with the other dependence: an expression
        // designating a templated entity is dependent as a by-address
        // template argument and not otherwise
        // ([`crate::builder::AstBuilder::template_arg_by_address`]), and
        // so is every expression built over one. The profile interned
        // first keeps the words; the other takes them after `BY_ADDRESS`.
        if self.types.profile_flags(p).contains(TypeFlags::DEPENDENT)
            != flags.contains(TypeFlags::DEPENDENT)
        {
            s.words.insert(0, BY_ADDRESS);
            p = self.types.profile(&s.words, e, flags);
        }
        self.types.profile_scratch = s;
        p
    }

    /// The identifier a member access on an object of dependent type
    /// keeps for the first level of its qualifier `nns` (clang's
    /// identifier nested-name-specifier: that name cannot be looked up in
    /// the object's class yet, [basic.lookup.qual.general]/2): the name
    /// of a template type parameter, a typedef or alias, or a
    /// non-template class or enumeration, written with no prefix and no
    /// `template`. `t.T::f()` mangles `sr1TE1f` and is not equivalent to
    /// `t.P::f()` for `T` = `P` (spec/abi.md "Mangling", WP-1029).
    pub fn spelled_member_qualifier(&self, nns: NnsId) -> Option<Symbol> {
        let Nns::Type { prefix: None, ty, template_kw: false } = self.types.nns_view(nns) else {
            return None;
        };
        self.spelled_type_name(ty)
    }

    /// The name `ty` is written with, when it is one identifier: a
    /// template type parameter, a typedef or alias, a using-declaration,
    /// or a non-template class or enumeration.
    fn spelled_type_name(&self, mut ty: QualType) -> Option<Symbol> {
        let d = loop {
            match self.types.view(ty.ty()) {
                TypeView::TemplateTypeParm(d) | TypeView::Record(d) | TypeView::Enum(d) => break d,
                TypeView::Typedef { decl, .. } => break decl,
                TypeView::Using { shadow, .. } => break shadow,
                TypeView::Elaborated { keyword: TagKeyword::None, nns: None, named } => ty = named,
                _ => return None,
            }
        };
        let node = self.decls.get(d);
        if matches!(
            node.kind(),
            DeclKind::ClassTemplateSpecialization | DeclKind::ClassTemplatePartialSpecialization
        ) {
            return None;
        }
        match self.names.view(node.name()) {
            DeclNameView::Identifier(s) => Some(s),
            _ => None,
        }
    }

    /// The words of qualifier `nns` as spelled, for a member access on an
    /// object of dependent type: clang keeps every level by name there,
    /// so `t.A::Self::f()`, `t.P::Self::f()` and `t.ns2::P::f()` are not
    /// equivalent to `t.P::f()` even when they name the same class
    /// (spec/abi.md "Mangling", WP-1029). A level that is not one
    /// identifier (a template-id, a splice) keeps its canonical word.
    fn spelled_nns_words(&self, nns: NnsId, w: &mut ProfileWalk<'_>) {
        let mut chain = Vec::new();
        let mut cur = Some(nns);
        while let Some(n) = cur {
            chain.push(n);
            cur = match self.types.nns_view(n) {
                Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Type { prefix, .. }
                | Nns::Identifier { prefix, .. } => prefix,
                Nns::Global | Nns::Splice(_) => None,
            };
        }
        w.out.push(chain.len() as u32);
        let name = |d: DeclId| match self.names.view(self.decls.get(d).name()) {
            DeclNameView::Identifier(s) => s.index(),
            _ => d.raw(),
        };
        for &n in chain.iter().rev() {
            match self.types.nns_view(n) {
                Nns::Global => w.out.extend([1, 0]),
                Nns::Namespace { ns, .. } => w.out.extend([2, name(ns)]),
                Nns::NamespaceAlias { alias, .. } => w.out.extend([3, name(alias)]),
                Nns::Type { ty, template_kw: false, .. }
                    if let Some(s) = self.spelled_type_name(ty) =>
                {
                    w.out.extend([4, s.index()]);
                }
                Nns::Identifier { name, .. } => w.out.extend([5, name.index()]),
                Nns::Type { .. } | Nns::Splice(_) => {
                    w.out.push(6);
                    self.emit_nns(Some(n), w);
                }
            }
        }
    }

    /// The profile words of `e`, without interning them.
    pub fn expr_profile_words(&self, e: ExprId) -> Vec<u32> {
        let mut words = Vec::new();
        self.profile_walk(e, &mut words, &mut Vec::new());
        words
    }

    /// True if `a` and `b` are equivalent ([temp.over.link]/5): their
    /// profiles are equal.
    pub fn exprs_equivalent(&self, a: ExprId, b: ExprId) -> bool {
        self.exprs_equivalent_in(a, b, &mut EquivScratch::default())
    }

    /// [`Ast::exprs_equivalent`] profiling into the buffers of `s`.
    pub fn exprs_equivalent_in(&self, a: ExprId, b: ExprId, s: &mut EquivScratch) -> bool {
        if a == b {
            return true;
        }
        s.a.clear();
        s.b.clear();
        self.profile_walk(a, &mut s.a, &mut s.stack);
        self.profile_walk(b, &mut s.b, &mut s.stack);
        s.a == s.b
    }

    /// True if `a` (at `shift.target`) and `b` (at `shift.source`) are
    /// equivalent after shifting `b`'s template parameter depths `>= shift.source`
    /// down by `shift.source - shift.target`, returning `false` if `b` names
    /// any template parameter in `shift.target..shift.source` (WP-5193).
    /// Read-only: allocates no AST expressions, declarations, or types.
    pub fn exprs_equivalent_shifted_in(
        &self,
        a: ExprId,
        b: ExprId,
        shift: DepthShift,
        s: &mut EquivScratch,
    ) -> bool {
        self.exprs_equivalent_shifted_remapped_in(a, b, shift, ProfileRemap::NONE, s)
    }

    /// [`Self::exprs_equivalent_shifted_in`] with an additional read-only
    /// [`ProfileRemap`] applied to `b` (WP-5193). Allocates no AST nodes.
    pub fn exprs_equivalent_shifted_remapped_in(
        &self,
        a: ExprId,
        b: ExprId,
        shift: DepthShift,
        remap: ProfileRemap<'_>,
        s: &mut EquivScratch,
    ) -> bool {
        self.try_exprs_equivalent_shifted_remapped_in(a, b, shift, remap, s).unwrap_or(false)
    }

    /// Compare the shifted expression profiles if both can be formed.
    /// Returns `None` when a profile refers to a removed enclosing parameter
    /// or cannot otherwise be represented.
    pub fn try_exprs_equivalent_shifted_in(
        &self,
        a: ExprId,
        b: ExprId,
        shift: DepthShift,
        s: &mut EquivScratch,
    ) -> Option<bool> {
        self.try_exprs_equivalent_shifted_remapped_in(a, b, shift, ProfileRemap::NONE, s)
    }

    fn try_exprs_equivalent_shifted_remapped_in(
        &self,
        a: ExprId,
        b: ExprId,
        shift: DepthShift,
        remap: ProfileRemap<'_>,
        s: &mut EquivScratch,
    ) -> Option<bool> {
        if !shift.is_active() && remap.is_empty() {
            return Some(self.exprs_equivalent_in(a, b, s));
        }
        let decls_active = !remap.decls.is_empty();
        s.a.clear();
        s.b.clear();
        if !self.profile_walk_mode(
            Work::Expr(a),
            Some(DepthShift::NONE),
            ProfileRemap::NONE,
            decls_active,
            &mut s.a,
            &mut s.stack,
        ) {
            return None;
        }
        if !self.profile_walk_mode(
            Work::Expr(b),
            Some(shift),
            remap,
            decls_active,
            &mut s.b,
            &mut s.stack,
        ) {
            return None;
        }
        Some(s.a == s.b)
    }

    /// True if canonical types `a` (at `shift.target`) and `b` (at
    /// `shift.source`) are equivalent after applying `shift` to `b`, returning
    /// `false` if `b` names any template parameter in
    /// `shift.target..shift.source` (WP-5193). Read-only.
    pub fn types_equivalent_shifted_in(
        &self,
        a: QualType,
        b: QualType,
        shift: DepthShift,
        s: &mut EquivScratch,
    ) -> bool {
        self.try_types_equivalent_shifted_in(a, b, shift, s).unwrap_or(false)
    }

    /// Compare the shifted canonical type profiles if both can be formed.
    /// Returns `None` when a profile refers to a removed enclosing parameter
    /// or cannot otherwise be represented.
    pub fn try_types_equivalent_shifted_in(
        &self,
        a: QualType,
        b: QualType,
        shift: DepthShift,
        s: &mut EquivScratch,
    ) -> Option<bool> {
        if !shift.is_active()
            || (!self.types.qflags(a).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                && !self.types.qflags(b).intersects(TypeFlags::DEPENDENT_INSTANTIATION))
        {
            return Some(self.types.same_type(a, b));
        }
        s.a.clear();
        s.b.clear();
        if !self.profile_walk_mode(
            Work::Type(a),
            Some(DepthShift::NONE),
            ProfileRemap::NONE,
            false,
            &mut s.a,
            &mut s.stack,
        ) {
            return None;
        }
        if !self.profile_walk_mode(
            Work::Type(b),
            Some(shift),
            ProfileRemap::NONE,
            false,
            &mut s.b,
            &mut s.stack,
        ) {
            return None;
        }
        Some(s.a == s.b)
    }

    fn profile_walk(&self, root: ExprId, out: &mut Vec<u32>, stack: &mut Vec<Work>) {
        let _ =
            self.profile_walk_mode(Work::Expr(root), None, ProfileRemap::NONE, false, out, stack);
    }

    fn profile_walk_mode(
        &self,
        root: Work,
        mode: Option<DepthShift>,
        remap: ProfileRemap<'_>,
        remap_decls_active: bool,
        out: &mut Vec<u32>,
        stack: &mut Vec<Work>,
    ) -> bool {
        stack.clear();
        stack.push(root);
        let mut w = ProfileWalk { out, stack, mode, remap, remap_decls_active, failed: false };
        while let Some(item) = w.stack.pop() {
            if w.failed {
                return false;
            }
            match item {
                Work::Word(x) => w.out.push(x),
                Work::Opt(None) | Work::OptType(None) => w.out.push(NONE),
                Work::Opt(Some(e)) | Work::Expr(e) => self.profile_node(e, &mut w),
                Work::Type(q) | Work::OptType(Some(q)) => self.profile_type_shifted(q, &mut w),
                Work::TargetType(q) => {
                    let saved = w.mode;
                    w.mode = Some(DepthShift::NONE);
                    w.stack.push(Work::RestoreMode(saved));
                    w.stack.push(Work::Type(q));
                }
                Work::RestoreMode(saved) => w.mode = saved,
                Work::Args(l) => self.profile_args_shifted(l, &mut w),
                Work::Nns(n) => self.profile_nns_shifted(n, &mut w),
                Work::TemplateName(tn) => self.profile_tname_shifted(tn, &mut w),
            }
        }
        !w.failed
    }

    fn map_decl(&self, d: DeclId, w: &ProfileWalk<'_>) -> DeclId {
        let first = self.first(d);
        if w.remap.decls.is_empty() {
            return first;
        }
        w.remap
            .decls
            .iter()
            .find(|&&(k, _)| k == d || k == first)
            .map_or(first, |&(_, v)| self.first(v))
    }

    fn canon_word(&self, q: QualType) -> u32 {
        self.types.canonical(q).raw()
    }

    fn emit_type(&self, q: QualType, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::Type(q));
        } else {
            w.out.push(self.canon_word(q));
        }
    }

    fn emit_opt_type(&self, q: Option<QualType>, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::OptType(q));
        } else {
            w.out.push(self.opt_canon_word(q));
        }
    }

    fn emit_args(&self, l: Option<ArgListId>, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::Args(l));
        } else {
            w.out.push(self.args_word(l));
        }
    }

    fn emit_nns(&self, n: Option<NnsId>, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::Nns(n));
        } else {
            w.out.push(self.nns_word(n));
        }
    }

    fn emit_tname(&self, tn: TemplateNameId, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::TemplateName(tn));
        } else {
            w.out.push(self.types.canonical_template_name(tn).raw());
        }
    }

    fn push_expr_operand(&self, op: ExprOperand, stack: &mut Vec<Work>) {
        match op {
            ExprOperand::Expr(e) => stack.extend([Work::Word(1), Work::Expr(e)]),
            ExprOperand::Profile(p) => match self.types.profile_expr(p) {
                Some(e) => stack.extend([Work::Word(1), Work::Expr(e)]),
                None => stack.extend([Work::Word(2), Work::Word(p.raw())]),
            },
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per canonical TypeView variant")]
    fn profile_type_shifted(&self, q: QualType, w: &mut ProfileWalk<'_>) {
        let shift = w.mode.unwrap_or(DepthShift::NONE);
        let c = self.types.canonical(q);
        if !w.remap_decls_active
            && !self.types.qflags(c).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        {
            w.out.extend([0, c.raw()]);
            return;
        }
        w.out.extend([1, u32::from(c.quals_bits())]);
        let mark = w.stack.len();
        match self.types.view(c.ty()) {
            TypeView::CanonTemplateTypeParm { depth, index, pack } => {
                let Some(d) = shift.map_depth(depth) else {
                    w.failed = true;
                    return;
                };
                w.out.extend([1, d, index, u32::from(pack)]);
            }
            TypeView::TemplateTypeParm(decl) => {
                w.out.push(1);
                if let Some(p) = self.template_parm(decl) {
                    let Some(d) = shift.map_depth(u32::from(p.depth)) else {
                        w.failed = true;
                        return;
                    };
                    w.out.extend([d, u32::from(p.index), u32::from(p.pack)]);
                } else {
                    w.out.extend([0, self.first(decl).raw(), 0]);
                }
            }
            TypeView::Pointer(x) => {
                w.out.push(2);
                w.stack.push(Work::Type(x));
            }
            TypeView::LValueRef(x) => {
                w.out.push(3);
                w.stack.push(Work::Type(x));
            }
            TypeView::RValueRef(x) => {
                w.out.push(4);
                w.stack.push(Work::Type(x));
            }
            TypeView::IncompleteArray(x) => {
                w.out.push(5);
                w.stack.push(Work::Type(x));
            }
            TypeView::Complex(x) => {
                w.out.push(6);
                w.stack.push(Work::Type(x));
            }
            TypeView::Atomic(x) => {
                w.out.push(7);
                w.stack.push(Work::Type(x));
            }
            TypeView::ExtQual { base, word } => {
                w.out.extend([8, word]);
                w.stack.push(Work::Type(base));
            }
            TypeView::QualifiedArray { quals, base } => {
                w.out.extend([9, u32::from(quals.bits())]);
                w.stack.push(Work::Type(QualType::unqual(base)));
            }
            TypeView::MemberPointer { pointee, class } => {
                w.out.push(10);
                w.stack.extend([Work::Type(pointee), Work::Type(QualType::unqual(class))]);
            }
            TypeView::ConstantArray(ca) => {
                w.out.extend([11, ca.size as u32, (ca.size >> 32) as u32]);
                w.stack.push(Work::Type(ca.elem));
            }
            TypeView::VariableArray { elem, size } => {
                w.out.push(12);
                w.stack.extend([Work::Type(elem), Work::Expr(size)]);
            }
            TypeView::DependentBitInt { signed, width } => {
                w.out.extend([13, u32::from(signed)]);
                self.push_expr_operand(width, w.stack);
            }
            TypeView::DependentSizedArray { elem, size } => {
                w.out.push(14);
                w.stack.push(Work::Type(elem));
                self.push_expr_operand(size, w.stack);
            }
            TypeView::DependentVector { elem, size, kind } => {
                w.out.extend([15, kind as u32]);
                w.stack.push(Work::Type(elem));
                self.push_expr_operand(size, w.stack);
            }
            TypeView::DependentAddrSpace { pointee, space } => {
                w.out.push(16);
                w.stack.push(Work::Type(pointee));
                self.push_expr_operand(space, w.stack);
            }
            TypeView::Function(p) => {
                let params = self.types.params(&p);
                w.out.extend([
                    17,
                    p.info().bits(),
                    u32::from(p.info().param_abis()),
                    params.len() as u32,
                ]);
                w.stack.push(Work::Type(p.ret()));
                for &pt in params {
                    w.stack.push(Work::Type(pt));
                }
                match self.types.exc_spec(&p) {
                    ExcSpec::None => w.stack.push(Work::Word(0)),
                    ExcSpec::Nothrow => w.stack.push(Work::Word(1)),
                    ExcSpec::DynamicNone => w.stack.push(Work::Word(2)),
                    ExcSpec::NothrowAttr => w.stack.push(Work::Word(3)),
                    ExcSpec::BasicNoexcept => w.stack.push(Work::Word(4)),
                    ExcSpec::Dynamic(tl) => {
                        let ts = self.types.type_list_types(tl);
                        w.stack.extend([Work::Word(5), Work::Word(ts.len() as u32)]);
                        for &t in ts {
                            w.stack.push(Work::Type(t));
                        }
                    }
                    ExcSpec::NoexceptExpr { expr, value } => match value {
                        NoexceptValue::False => w.stack.push(Work::Word(0)),
                        NoexceptValue::True => w.stack.push(Work::Word(1)),
                        NoexceptValue::Dependent(prof) => {
                            let e = self.types.profile_expr(prof).unwrap_or(expr);
                            w.stack.extend([Work::Word(6), Work::Expr(e)]);
                        }
                    },
                    ExcSpec::DependentNoexcept(prof) => match self.types.profile_expr(prof) {
                        Some(e) => w.stack.extend([Work::Word(6), Work::Expr(e)]),
                        None => w.stack.extend([Work::Word(7), Work::Word(prof.raw())]),
                    },
                    ExcSpec::Deferred(d) => w.stack.extend([Work::Word(8), Work::Word(d.raw())]),
                }
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                w.out.push(18);
                w.stack.extend([Work::TemplateName(name), Work::Args(Some(args))]);
            }
            TypeView::DependentName { keyword, nns, name } => {
                w.out.extend([19, keyword as u32, name.index()]);
                w.stack.push(Work::Nns(Some(nns)));
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                w.out.extend([20, keyword as u32, name.index()]);
                w.stack.extend([Work::Nns(Some(nns)), Work::Args(Some(args))]);
            }
            TypeView::PackExpansion { pattern, num_expansions } => {
                w.out.extend([21, num_expansions.unwrap_or(0)]);
                w.stack.push(Work::Type(pattern));
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                w.out.push(22);
                w.stack.push(Work::Type(pattern));
                self.push_expr_operand(index, w.stack);
            }
            TypeView::DependentDecltype(prof) => {
                w.out.push(23);
                match self.types.profile_expr(prof) {
                    Some(e) => w.stack.extend([Work::Word(1), Work::Expr(e)]),
                    None => w.stack.extend([Work::Word(2), Work::Word(prof.raw())]),
                }
            }
            TypeView::Decltype { expr, .. } => {
                w.out.push(23);
                w.stack.extend([Work::Word(1), Work::Expr(expr)]);
            }
            TypeView::TypeOf { operand, unqual, .. } => {
                w.out.extend([24, u32::from(unqual)]);
                match operand {
                    TypeOfOperand::Expr(e) => w.stack.extend([Work::Word(1), Work::Expr(e)]),
                    TypeOfOperand::Profile(p) => match self.types.profile_expr(p) {
                        Some(e) => w.stack.extend([Work::Word(1), Work::Expr(e)]),
                        None => w.stack.extend([Work::Word(2), Work::Word(p.raw())]),
                    },
                    TypeOfOperand::Type(t) => w.stack.extend([Work::Word(3), Work::Type(t)]),
                }
            }
            TypeView::UnaryTransform { kind, base, .. } => {
                w.out.extend([25, kind as u32]);
                w.stack.push(Work::Type(base));
            }
            TypeView::Auto { keyword, deduced, concept, args, pack } => {
                w.out.extend([
                    26,
                    keyword as u32,
                    u32::from(pack),
                    concept.map_or(NONE, |d| self.first(d).raw()),
                ]);
                w.stack.extend([Work::OptType(deduced), Work::Args(args)]);
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                w.out.push(27);
                w.stack.extend([Work::TemplateName(name), Work::OptType(deduced)]);
            }
            TypeView::Splice { operand, .. } => {
                w.out.push(28);
                self.push_expr_operand(operand, w.stack);
            }
            TypeView::SubstTemplateTypeParmPack { associated, index, pack } => {
                w.out.extend([29, self.first(associated).raw(), index]);
                w.stack.push(Work::Args(Some(pack)));
            }
            TypeView::Record(d) => w.out.extend([30, self.map_decl(d, w).raw()]),
            TypeView::Enum(d) => w.out.extend([31, self.map_decl(d, w).raw()]),
            TypeView::UnresolvedUsing(d) => w.out.extend([32, self.map_decl(d, w).raw()]),
            TypeView::BitInt { signed, width, .. } => {
                w.out.extend([33, u32::from(signed), width]);
            }
            TypeView::Vector { elem, count, kind, .. } => {
                w.out.extend([34, count, kind as u32]);
                w.stack.push(Work::Type(elem));
            }
            TypeView::Invalid | TypeView::Builtin(_) => w.out.extend([35, c.raw()]),
            TypeView::Paren(x)
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::Elaborated { named: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. }
            | TypeView::InjectedClassName { injected: x, .. }
            | TypeView::Attributed { equivalent: x, .. }
            | TypeView::Decayed { adjusted: x, .. } => {
                w.out.push(36);
                w.stack.push(Work::Type(x));
            }
        }
        w.stack[mark..].reverse();
    }

    fn profile_args_shifted(&self, l: Option<ArgListId>, w: &mut ProfileWalk<'_>) {
        let Some(l) = l else {
            w.out.push(NONE);
            return;
        };
        let canon = self.types.canonical_args(l);
        let args = self.types.args(canon);
        if !w.remap_decls_active
            && !self.types.arg_list_flags(canon).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            && !args.iter().any(|a| matches!(a.view(), ArgView::Expr { profile: None, .. }))
        {
            w.out.extend([0, canon.raw()]);
            return;
        }
        w.out.extend([1, args.len() as u32]);
        let mark = w.stack.len();
        for &a in args {
            match a.view() {
                ArgView::Type(t) => w.stack.extend([Work::Word(1), Work::Type(t)]),
                ArgView::Expr { expr, profile } => {
                    let e = profile.and_then(|p| self.types.profile_expr(p)).unwrap_or(expr);
                    w.stack.extend([Work::Word(2), Work::Expr(e)]);
                }
                ArgView::Profile(p) => match self.types.profile_expr(p) {
                    Some(e) => w.stack.extend([Work::Word(2), Work::Expr(e)]),
                    None => w.stack.extend([Work::Word(3), Work::Word(p.raw())]),
                },
                ArgView::Value { value, ty } => {
                    w.stack.extend([Work::Word(4), Work::Word(value.raw()), Work::Type(ty)]);
                }
                ArgView::Template(tn) => w.stack.extend([Work::Word(5), Work::TemplateName(tn)]),
                ArgView::TemplateExpansion { name, num_expansions } => {
                    w.stack.extend([
                        Work::Word(6),
                        Work::Word(num_expansions.unwrap_or(0)),
                        Work::TemplateName(name),
                    ]);
                }
                ArgView::Pack(inner) => w.stack.extend([Work::Word(7), Work::Args(Some(inner))]),
                ArgView::Null => w.stack.push(Work::Word(8)),
            }
        }
        w.stack[mark..].reverse();
    }

    fn profile_nns_shifted(&self, n: Option<NnsId>, w: &mut ProfileWalk<'_>) {
        let Some(n) = n else {
            w.out.push(NONE);
            return;
        };
        let canon = self.types.canonical_nns(n);
        if !w.remap_decls_active
            && !self.types.nns_flags(canon).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        {
            w.out.extend([0, canon.raw()]);
            return;
        }
        let mark = w.stack.len();
        match self.types.nns_view(canon) {
            Nns::Global => w.out.push(1),
            Nns::Namespace { prefix, ns } | Nns::NamespaceAlias { prefix, ns, .. } => {
                w.out.extend([2, self.first(ns).raw()]);
                w.stack.push(Work::Nns(prefix));
            }
            Nns::Type { prefix, ty, template_kw } => {
                w.out.extend([3, u32::from(template_kw)]);
                w.stack.extend([Work::Nns(prefix), Work::Type(ty)]);
            }
            Nns::Identifier { prefix, name } => {
                w.out.extend([4, name.index()]);
                w.stack.push(Work::Nns(prefix));
            }
            Nns::Splice(e) => {
                w.out.push(5);
                w.stack.push(Work::Expr(e));
            }
        }
        w.stack[mark..].reverse();
    }

    fn profile_tname_shifted(&self, tn: TemplateNameId, w: &mut ProfileWalk<'_>) {
        let shift = w.mode.unwrap_or(DepthShift::NONE);
        let canon = self.types.canonical_template_name(tn);
        if !w.remap_decls_active
            && !self.types.template_name_flags(canon).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        {
            w.out.extend([0, canon.raw()]);
            return;
        }
        let mark = w.stack.len();
        match self.types.template_name_view(canon) {
            TemplateName::Template(d) => w.out.extend([1, self.map_decl(d, w).raw()]),
            TemplateName::Qualified { underlying, .. } | TemplateName::Using { underlying, .. } => {
                w.stack.push(Work::TemplateName(underlying));
            }
            TemplateName::DependentIdentifier { nns, name } => {
                w.out.extend([2, name.index()]);
                w.stack.push(Work::Nns(Some(nns)));
            }
            TemplateName::DependentOperator { nns, op } => {
                w.out.extend([3, u32::from(op)]);
                w.stack.push(Work::Nns(Some(nns)));
            }
            TemplateName::TemplateTemplateParm { depth, index, pack, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, index, pack } => {
                let Some(d) = shift.map_depth(depth) else {
                    w.failed = true;
                    return;
                };
                w.out.extend([4, d, index, u32::from(pack)]);
            }
            TemplateName::SubstTemplateTemplateParm { replacement, .. } => {
                w.stack.push(Work::TemplateName(replacement));
            }
            TemplateName::SubstTemplateTemplateParmPack { associated, index, args } => {
                w.out.extend([5, self.first(associated).raw(), index]);
                w.stack.push(Work::Args(Some(args)));
            }
            TemplateName::Overloaded(ds) => {
                let decls = self.types.name_decls(ds);
                w.out.extend([6, decls.len() as u32]);
                for &d in decls {
                    w.out.push(self.first(d).raw());
                }
            }
            TemplateName::Splice { expr, profile } => {
                let e = profile.and_then(|p| self.types.profile_expr(p)).unwrap_or(expr);
                w.out.push(7);
                w.stack.push(Work::Expr(e));
            }
            TemplateName::SpliceProfile(prof) => match self.types.profile_expr(prof) {
                Some(e) => {
                    w.out.push(7);
                    w.stack.push(Work::Expr(e));
                }
                None => w.out.extend([8, prof.raw()]),
            },
        }
        w.stack[mark..].reverse();
    }

    /// The words of the type a dependent `^^type-id` reflects: a
    /// top-level alias (a typedef-name or an alias template
    /// specialization, under elaboration, `using` and parentheses only) is the
    /// alias, not its type ([meta.reflection], as
    /// [`Ast::reflection_type`] keeps it once substituted), so `^^AT<T>`
    /// and `^^A<T>` differ; any other type is its canonical type.
    fn reflected_type_words(&self, q: QualType, w: &mut ProfileWalk<'_>) {
        use super::TypeView;
        let mut cur = q;
        while cur.quals_bits() == 0 {
            match self.types.view(cur.ty()) {
                TypeView::Elaborated { named, .. } => cur = named,
                TypeView::Using { underlying, .. } => cur = underlying,
                TypeView::Paren(inner) => cur = inner,
                TypeView::Typedef { decl, .. } => {
                    w.out.extend([1, self.map_decl(decl, w).raw()]);
                    return;
                }
                TypeView::TemplateSpecialization { name, args, alias: true, .. } => {
                    w.out.push(2);
                    self.emit_tname(name, w);
                    self.emit_args(Some(args), w);
                    return;
                }
                _ => break,
            }
        }
        w.out.push(0);
        self.emit_type(q, w);
    }

    fn opt_canon_word(&self, q: Option<QualType>) -> u32 {
        q.map_or(NONE, |q| self.canon_word(q))
    }

    fn args_word(&self, l: Option<ArgListId>) -> u32 {
        l.map_or(NONE, |l| self.types.canonical_args(l).raw())
    }

    fn nns_word(&self, n: Option<NnsId>) -> u32 {
        n.map_or(NONE, |n| self.types.canonical_nns(n).raw())
    }

    /// The words identifying declaration `d` (canonical rules above).
    fn decl_words(&self, d: DeclId, w: &mut ProfileWalk<'_>) {
        let node = self.decls.get(d);
        match node.kind() {
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => {
                let Some(p) = self.template_parm(d) else {
                    w.out.extend([D_DECL, self.first(d).raw()]);
                    return;
                };
                let depth = match w.mode {
                    Some(sh) => {
                        let Some(d) = sh.map_depth(u32::from(p.depth)) else {
                            w.failed = true;
                            return;
                        };
                        d
                    }
                    None => u32::from(p.depth),
                };
                let pos = (depth << 16) | u32::from(p.index);
                if node.kind() == DeclKind::NonTypeTemplateParm {
                    w.out.extend([D_NTTP, pos, u32::from(p.pack)]);
                    self.nttp_type_words(node.ty(), w);
                } else {
                    w.out.extend([D_TEMPLATE_PARM, pos, u32::from(p.pack)]);
                }
            }
            DeclKind::ParmVar => {
                // Position, pack-ness and function-scope depth (clang's
                // `VisitDecl` for a `ParmVarDecl`): `a` of
                // `void (*)(T a, decltype(a))` is not the outer `a`.
                let (index, pack, depth) = self.decls.param(d).map_or((0, false, 0), |p| {
                    (u32::from(p.index), p.flags & ParamData::PACK != 0, p.scope_depth())
                });
                // A requires-expression's parameters are a scope of their own.
                let in_requires = node
                    .ctx()
                    .is_some_and(|c| self.decls.get(c).kind() == DeclKind::RequiresExprBody);
                let pos = index
                    | (u32::from(pack) << 16)
                    | (u32::from(in_requires) << 17)
                    | (depth << 18);
                w.out.extend([D_PARM, pos]);
                if let Some(&(_, ty)) = w.remap.parms.iter().find(|&&(p, _)| p == d) {
                    if w.mode.is_some() {
                        w.stack.push(Work::TargetType(ty));
                    } else {
                        w.out.push(self.canon_word(ty));
                    }
                } else {
                    self.emit_opt_type(node.ty(), w);
                }
            }
            DeclKind::ContractResultName => w.out.push(D_RESULT_NAME),
            _ => w.out.extend([D_DECL, self.map_decl(d, w).raw()]),
        }
    }

    /// The type of a non-type template parameter, ignoring the
    /// type-constraint of a top-level placeholder ([temp.over.link]/6.2,
    /// clang's `getUnconstrainedType`): `D` of `template <C auto D>` and of
    /// `template <auto D>` profile alike, so `decltype(D)` in the
    /// immediately-declared constraints `C<decltype(D)>` and
    /// `C2<decltype(D)>` of two templates names one type and their atoms
    /// can subsume ([temp.param]/5, [temp.constr.order]). Two words:
    /// `[0, canonical type]` or `[1, keyword | pack | qualifiers]`.
    fn nttp_type_words(&self, q: Option<QualType>, w: &mut ProfileWalk<'_>) {
        if let Some(q) = q {
            let c = self.types.canonical(q);
            if let TypeView::Auto { keyword, deduced: None, pack, .. } = self.types.view(c.ty()) {
                let bits =
                    keyword as u32 | (u32::from(pack) << 4) | (u32::from(c.quals_bits()) << 8);
                w.out.extend([1, bits]);
                return;
            }
        }
        w.out.push(0);
        self.emit_opt_type(q, w);
    }

    /// The written template arguments of a reference to `d`. A
    /// non-dependent list naming a specialization is implied by the
    /// specialization itself and is left out (clang's canonical
    /// `VisitDeclRefExpr` profiles no written arguments): its
    /// non-dependent argument expressions have no profile, so keeping them
    /// would make `mag<1>` in a redeclared requires-clause differ.
    fn ref_args(&self, d: DeclId, l: Option<ArgListId>, w: &mut ProfileWalk<'_>) {
        match l {
            Some(l)
                if !self.types.arg_list_flags(l).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                    && !matches!(
                        self.decls.get(d).kind(),
                        DeclKind::FunctionTemplate | DeclKind::VarTemplate
                    ) =>
            {
                w.out.push(NONE);
            }
            _ => self.push_args(l, w),
        }
    }

    /// The explicit template arguments `l` of a name: the canonical list,
    /// or, when it holds a non-dependent expression (which has no profile
    /// and is canonical only as itself: `C::template g<1>()`, a list no
    /// parameter has converted yet), [`ARGS_EXPR`] and each argument, an
    /// expression by its profile, so a redeclaration's equivalent
    /// arguments are equal ([temp.over.link]/5; WP-1169).
    fn push_args(&self, l: Option<ArgListId>, w: &mut ProfileWalk<'_>) {
        if w.mode.is_some() {
            w.stack.push(Work::Args(l));
            return;
        }
        let Some(l) = l else { return w.out.push(NONE) };
        let canon = self.types.canonical_args(l);
        let args = self.types.args(canon);
        if !args.iter().any(|a| matches!(a.view(), ArgView::Expr { profile: None, .. })) {
            return w.out.push(canon.raw());
        }
        w.out.extend([ARGS_EXPR, args.len() as u32]);
        for &a in args {
            match a.view() {
                ArgView::Expr { expr, profile: None } => {
                    w.stack.extend([Work::Word(a.kind as u32), Work::Expr(expr)]);
                }
                _ => w.stack.extend([a.kind as u32, a.a, a.b].map(Work::Word)),
            }
        }
    }

    /// Pushes a length-prefixed expression list.
    fn push_list(&self, l: ListId, stack: &mut Vec<Work>) {
        stack.push(Work::Word(self.lists.len(l) as u32));
        stack.extend(self.lists.iter::<ExprId>(l).map(Work::Expr));
    }

    /// Emits the header words of `e` to `w.out` and pushes its remaining
    /// items (in order) onto `w.stack`.
    #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
    fn profile_node(&self, e: ExprId, w: &mut ProfileWalk<'_>) {
        let x = &self.exprs;
        let n = *x.get(e);
        let k = n.kind();
        let aux = u32::from(n.aux());
        let id = |raw: u32| ExprId::from_raw(raw);
        let mark = w.stack.len();
        match k {
            // ----- transparent nodes
            K::ImplicitCastExpr
            | K::ConstantExpr
            | K::MaterializeTemporaryExpr
            | K::CXXBindTemporaryExpr
            | K::ExprWithCleanups => w.stack.push(Work::Opt(id(n.a()))),
            K::SubstNonTypeTemplateParmExpr => w.stack.push(Work::Opt(id(n.b()))),
            K::OpaqueValueExpr => match x.opaque_source(e) {
                Some(s) => w.stack.push(Work::Expr(s)),
                None => w.out.push(tag(k, 0)),
            },

            // ----- literals: value and type
            K::IntegerLiteral => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                match x.int_value(e) {
                    Some(v) => w.out.extend([0, v as u32, (v >> 32) as u32]),
                    None => w.out.extend([1, x.literal_const(e).map_or(NONE, RawId::raw)]),
                }
            }
            K::FloatingLiteral => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                w.out.push(x.literal_const(e).map_or(NONE, RawId::raw));
            }
            K::CharacterLiteral => {
                w.out.push(tag(k, aux));
                self.emit_type(n.ty(), w);
                w.out.push(n.a());
            }
            // Interned by (encoding, code units); the type carries the length.
            K::StringLiteral => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                w.out.push(n.a());
            }
            K::CXXBoolLiteralExpr => w.out.push(tag(k, u32::from(x.bool_value(e)))),
            // A label is local to its function: its declaration identifies it.
            K::AddrLabelExpr => w.out.extend([tag(k, 0), n.a()]),
            K::CXXNullPtrLiteralExpr
            | K::GNUNullExpr
            | K::ImplicitValueInitExpr
            | K::CXXScalarValueInitExpr => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
            }

            // ----- names
            K::DeclRefExpr => {
                w.out.push(tag(k, 0));
                self.decl_words(x.decl(e), w);
                self.ref_args(x.decl(e), x.decl_ref_extra(e).and_then(|r| r.template_args), w);
            }
            K::MemberExpr => {
                w.out.push(tag(k, u32::from(n.has(ExprFlags::ARROW))));
                self.decl_words(x.decl(e), w);
                self.ref_args(x.decl(e), x.decl_ref_extra(e).and_then(|r| r.template_args), w);
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::CXXThisExpr => w.out.push(tag(k, u32::from(x.this_is_implicit(e)))),
            K::PredefinedExpr | K::SourceLocExpr => w.out.push(tag(k, aux)),
            K::UnresolvedLookupExpr => {
                w.out.extend([tag(k, aux & 1), n.a()]);
                // `V<args>` for a variable template template parameter:
                // the parameter by position (P2841R7 [temp.over.link]/5).
                if let Some(d) = self.lists.iter::<DeclId>(ListId::new(n.b())).next()
                    && self.decls.get(d).kind() == DeclKind::TemplateTemplateParm
                {
                    w.out.pop();
                    self.decl_words(d, w);
                }
                self.emit_nns(self.templates.expr_nns.get(e).copied(), w);
                self.push_args(self.templates.expr_targs.get(e).copied(), w);
            }
            K::DependentScopeDeclRefExpr => {
                w.out.push(tag(k, 0));
                self.emit_nns(NnsId::from_raw(n.a()), w);
                w.out.push(n.b());
                self.push_args(self.templates.expr_targs.get(e).copied(), w);
            }
            K::CXXDependentScopeMemberExpr => {
                let base = id(n.a());
                // The arrow only matters with an explicit object.
                let arrow = u32::from(base.is_some() && aux & 1 != 0);
                let nns = self.templates.expr_nns.get(e).copied();
                // Behind an explicit object of dependent type the qualifier
                // is kept as spelled (`spelled_nns_words`).
                let spelled = base
                    .filter(|&b| {
                        self.exprs.get(b).is_type_dependent()
                            && !(self.exprs.get(b).kind() == K::CXXThisExpr
                                && self.exprs.this_is_implicit(b))
                    })
                    .and(nns);
                w.out.extend([tag(k, arrow | u32::from(spelled.is_some()) << 1), n.b()]);
                if spelled.is_some() {
                    w.out.push(NONE);
                } else {
                    self.emit_nns(nns, w);
                }
                self.push_args(self.templates.expr_targs.get(e).copied(), w);
                if let Some(q) = spelled {
                    self.spelled_nns_words(q, w);
                }
                w.stack.push(Work::Opt(base));
            }
            K::SizeOfPackExpr => {
                w.out.push(tag(k, 0));
                match DeclId::from_raw(n.a()) {
                    Some(d) => self.decl_words(d, w),
                    None => w.out.push(NONE),
                }
            }

            // ----- operators
            K::UnaryOperator | K::ParenExpr | K::PackExpansionExpr | K::CXXNoexceptExpr => {
                let detail = if k == K::UnaryOperator { aux } else { 0 };
                w.out.push(tag(k, detail));
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::BinaryOperator | K::ArraySubscriptExpr | K::PackIndexingExpr => {
                let detail = if k == K::BinaryOperator { aux } else { 0 };
                w.out.push(tag(k, detail));
                w.stack.extend([Work::Opt(id(n.a())), Work::Opt(id(n.b()))]);
            }
            K::CompoundAssignOperator => {
                w.out.push(tag(k, aux));
                w.stack.extend([Work::Opt(id(n.a())), Work::Expr(x.compound_assign(e).rhs)]);
            }
            K::ConditionalOperator => {
                let [t, f] = x.cond_arms(e);
                w.out.push(tag(k, 0));
                w.stack.extend([Work::Opt(id(n.a())), Work::Expr(t), Work::Expr(f)]);
            }
            K::CXXFoldExpr => {
                w.out.push(tag(k, aux));
                w.stack.extend([Work::Opt(id(n.a())), Work::Opt(id(n.b()))]);
            }
            K::CallExpr | K::CXXMemberCallExpr | K::CXXOperatorCallExpr => {
                let detail = if k == K::CXXOperatorCallExpr { aux } else { 0 };
                w.out.push(tag(k, detail));
                w.stack.push(Work::Opt(id(n.a())));
                self.push_list(ListId::new(n.b()), w.stack);
            }
            // Profiled in its syntactic form, like clang.
            K::PseudoObjectExpr => w.stack.push(Work::Expr(x.pseudo_syntactic(e, &self.lists))),
            K::CXXRewrittenBinaryOperator => {
                let (op, written) = x.rewritten_written(e);
                w.out.push(tag(k, op as u32));
                self.push_list(written, w.stack);
            }
            K::InitListExpr if let Some(written) = x.syntactic_list(e) => {
                // A semantic list can give nested designators and written
                // subobject braces the same tree. Profile their written
                // clauses so a dependent type retains the right expression.
                w.stack.push(Work::Expr(written));
            }
            K::BinaryConditionalOperator | K::ParenListExpr | K::InitListExpr => {
                w.out.push(tag(k, 0));
                self.push_list(ListId::new(n.a()), w.stack);
            }
            K::DesignatedInitExpr => {
                // clang `VisitDesignatedInitExpr`: the designators, then
                // the initializer.
                let ds = x.designators(e);
                w.out.push(tag(k, ds.len() as u32));
                for d in ds {
                    match *d {
                        crate::expr::Designator::Field { name, .. } => {
                            w.stack.extend([Work::Word(1), Work::Word(name.index())]);
                        }
                        crate::expr::Designator::Index { index, .. } => {
                            w.stack.extend([Work::Word(2), Work::Expr(index)]);
                        }
                        crate::expr::Designator::Range { first, last, .. } => {
                            w.stack.extend([Work::Word(3), Work::Expr(first), Work::Expr(last)]);
                        }
                    }
                }
                w.stack.push(Work::Opt(id(n.a())));
            }

            // ----- casts and construction: the written type matters
            K::CStyleCastExpr
            | K::CXXFunctionalCastExpr
            | K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr
            | K::BuiltinBitCastExpr => {
                w.out.push(tag(k, aux | ((n.value_category() as u32) << 8)));
                self.emit_type(n.ty(), w);
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::CXXUnresolvedConstructExpr => {
                let t = x.unresolved_construct_type(e);
                w.out.push(tag(k, aux & 1));
                self.emit_type(t, w);
                self.push_list(ListId::new(n.a()), w.stack);
            }
            K::CXXParenListInitExpr => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                self.push_list(ListId::new(n.a()), w.stack);
            }
            // ImplicitValueInit / CXXScalarValueInit: with the null literals above.
            K::CXXConstructExpr | K::CXXTemporaryObjectExpr => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                self.decl_words(x.constructor(e), w);
                self.push_list(ListId::new(n.b()), w.stack);
            }
            K::CompoundLiteralExpr => {
                w.out.push(tag(k, 0));
                self.emit_type(n.ty(), w);
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::CXXDefaultArgExpr => {
                w.out.push(tag(k, 0));
                self.decl_words(x.default_arg_param(e), w);
            }
            K::CXXDefaultInitExpr => {
                w.out.push(tag(k, 0));
                self.decl_words(x.default_init_field(e), w);
            }
            K::ArrayInitLoopExpr | K::DesignatedInitUpdateExpr => {
                w.out.push(tag(k, 0));
                w.stack.extend([Work::Opt(id(n.a())), Work::Opt(id(n.b()))]);
            }
            K::ArrayInitIndexExpr | K::NoInitExpr => w.out.push(tag(k, 0)),

            // ----- memory, exceptions, RTTI
            K::CXXNewExpr => {
                let ne = x.new_extra(e);
                // The initialization style too, as clang's profile: `new
                // B(3)` and `new B{3}` are not equivalent (WP-1214).
                let detail = u32::from(n.has(ExprFlags::GLOBAL))
                    | (u32::from(n.has(ExprFlags::ARRAY_FORM)) << 1)
                    | ((x.new_init_style(e) as u32) << 2);
                w.out.push(tag(k, detail));
                self.emit_type(ne.allocated_ty, w);
                w.stack.extend([Work::Opt(ne.array_size), Work::Opt(ne.init)]);
                match ne.placement {
                    Some(p) => self.push_list(p, w.stack),
                    None => w.stack.push(Work::Word(0)),
                }
            }
            K::CXXDeleteExpr => {
                let detail = u32::from(n.has(ExprFlags::GLOBAL))
                    | (u32::from(n.has(ExprFlags::ARRAY_FORM)) << 1);
                w.out.push(tag(k, detail));
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::CXXThrowExpr => {
                w.out.push(tag(k, 0));
                w.stack.push(Work::Opt(x.throw_operand(e)));
            }
            // `p->~T` (WP-121): the object, the arrow and the destroyed type.
            K::CXXPseudoDestructorExpr => {
                let (base, arrow, destroyed) = x.pseudo_destructor(e);
                w.out.push(tag(k, u32::from(arrow)));
                self.emit_type(destroyed, w);
                w.stack.push(Work::Expr(base));
            }
            K::CXXTypeidExpr => match x.typeid_operand(e) {
                TypeidOperand::Type(t) => {
                    w.out.push(tag(k, 1));
                    self.emit_type(t, w);
                }
                TypeidOperand::Expr(o) => {
                    w.out.push(tag(k, 0));
                    w.stack.push(Work::Expr(o));
                }
            },

            // ----- traits
            K::UnaryExprOrTypeTraitExpr => {
                if n.has(ExprFlags::ARG_IS_TYPE) {
                    w.out.push(tag(k, aux | 0x100));
                    self.emit_opt_type(x.trait_type_arg(e), w);
                } else {
                    w.out.push(tag(k, aux));
                    w.stack.push(Work::Opt(id(n.a())));
                }
            }
            K::TypeTraitExpr => {
                let l = x.type_trait_args(e);
                w.out.extend([tag(k, aux), self.lists.len(l) as u32]);
                for t in self.lists.iter::<QualType>(l) {
                    self.emit_type(t, w);
                }
            }
            K::ArrayTypeTraitExpr => {
                w.out.push(tag(k, aux));
                self.emit_type(x.array_trait_type(e), w);
                w.stack.push(Work::Opt(x.array_trait(e).dim));
            }
            K::ExpressionTraitExpr => {
                w.out.push(tag(k, aux));
                w.stack.push(Work::Expr(x.expression_trait_operand(e)));
            }
            K::IntegerPackExpr => {
                w.out.push(tag(k, 0));
                w.stack.push(Work::Opt(id(n.a())));
            }
            K::RequiresExpr => match self.requires_of(e) {
                Some(r) => {
                    // A copy that waits for its levels has the pattern's
                    // requirements: the levels tell two copies apart, and
                    // a copy from the pattern (WP-5676).
                    let levels = x.requires_levels(e);
                    let detail = u32::from(levels.is_some());
                    w.out.extend([tag(k, detail), self.lists.len(r.params) as u32]);
                    for p in self.lists.iter::<DeclId>(r.params) {
                        self.emit_opt_type(self.decls.get(p).ty(), w);
                    }
                    let reqs = self.templates.requirements(r);
                    w.out.push(reqs.len() as u32);
                    if let Some(l) = levels {
                        let (i, n) = l.pack.unwrap_or((NONE, NONE));
                        w.out.extend([i, n, self.lists.len(l.locals) as u32]);
                        for v in self.lists.iter::<DeclId>(l.locals) {
                            self.decl_words(v, w);
                        }
                        self.emit_args(Some(l.args), w);
                    }
                    for req in reqs {
                        match *req {
                            Requirement::Simple(s) => {
                                w.stack.extend([Work::Word(R_SIMPLE), Work::Expr(s)]);
                            }
                            Requirement::Type(t, _) => {
                                w.stack.push(Work::Word(R_TYPE));
                                if w.mode.is_some() {
                                    w.stack.push(Work::Type(t));
                                } else {
                                    w.stack.push(Work::Word(self.canon_word(t)));
                                }
                            }
                            Requirement::Compound { expr, noexcept, constraint } => {
                                let word = R_COMPOUND | (u32::from(noexcept.is_some()) << 8);
                                w.stack.extend([
                                    Work::Word(word),
                                    Work::Expr(expr),
                                    Work::Opt(constraint),
                                ]);
                            }
                            Requirement::Nested(c) => {
                                w.stack.extend([Work::Word(R_NESTED), Work::Expr(c)]);
                            }
                        }
                    }
                }
                None => w.out.extend([tag(k, 0) | UNIQUE, e.raw()]),
            },
            K::ConceptSpecializationExpr => {
                w.out.push(tag(k, 0));
                match DeclId::from_raw(n.a()) {
                    // A concept template parameter by position (P2841R7
                    // [temp.over.link]/5).
                    Some(c) if self.decls.get(c).kind() == DeclKind::TemplateTemplateParm => {
                        self.decl_words(c, w);
                    }
                    Some(c) => w.out.push(self.first(c).raw()),
                    None => w.out.push(NONE),
                }
                self.emit_args(ArgListId::from_raw(n.b()), w);
            }

            // ----- a reflection: its value (interned, so equal values
            // are one id) once known. A dependent one profiles its
            // operand structurally, so the reflection operands of
            // `C<^^T*>` in two templates are equivalent
            // ([temp.over.link]/5): a dependent qualified name (`^^T::x`)
            // as that name, a type as [`Self::reflected_type_words`]
            // (its top-level alias kept, [meta.reflection]), a template
            // by its canonical name, a declaration by the declaration
            // rules above.
            K::CXXReflectExpr => {
                use crate::reflect::Reflectee;
                if let Some(v) = x.reflect_value(e) {
                    w.out.extend([tag(k, 2), v.raw()]);
                } else if let Some(name) = x.reflect_dependent_name(e) {
                    w.out.push(tag(k, 3));
                    w.stack.push(Work::Expr(name));
                } else {
                    match self.reflect_operand(e) {
                        Reflectee::Type(q) => {
                            w.out.push(tag(k, 1));
                            self.reflected_type_words(q, w);
                        }
                        Reflectee::Template(t) => {
                            w.out.push(tag(k, 4));
                            self.emit_tname(t, w);
                            self.emit_nns(self.templates.expr_nns.get(e).copied(), w);
                        }
                        Reflectee::Decl(d) => {
                            w.out.push(tag(k, 5));
                            self.decl_words(d, w);
                            let l = self.templates.expr_targs.get(e).copied();
                            self.ref_args(d, l, w);
                        }
                        _ => w.out.extend([tag(k, 0) | UNIQUE, e.raw()]),
                    }
                }
            }

            // ----- a dependent splice `[: r :]`, `template [: r :] < args >`
            // or a member splice `x.[: r :]` / `p->[: r :]`: its operand
            // (and object expression) structurally, and the template
            // arguments as written, so the same splice written in two
            // templates is equivalent ([temp.over.link]/5, P2996
            // [temp.type]: dependent splice-specifiers are equivalent
            // when their constant-expressions are). The detail tells the
            // three forms apart (WP-884).
            K::CXXSpliceExpr => {
                let base = x.splice_base(e);
                let form = base.map_or(0, |(_, arrow)| 1 + u32::from(arrow));
                w.out.push(tag(k, form));
                self.emit_args(x.splice_template_args(e), w);
                w.stack.push(Work::Expr(x.splice_operand(e)));
                w.stack.push(Work::Opt(base.map(|(b, _)| b)));
            }

            // ----- no equivalence rule: equal only to itself
            K::UserDefinedLiteral
            | K::ImaginaryLiteral
            | K::EmbedExpr
            | K::UnresolvedMemberExpr
            | K::SubstNonTypeTemplateParmPackExpr
            | K::FunctionParmPackExpr
            | K::CXXInheritedCtorInitExpr
            | K::CXXStdInitializerListExpr
            | K::OffsetOfExpr
            | K::LambdaExpr
            | K::CoawaitExpr
            | K::DependentCoawaitExpr
            | K::CoyieldExpr
            | K::StmtExpr
            | K::ChooseExpr
            | K::GenericSelectionExpr
            | K::VAArgExpr
            | K::AtomicExpr
            | K::ShuffleVectorExpr
            | K::ConvertVectorExpr
            | K::ExtVectorElementExpr
            | K::RecoveryExpr
            | K::CXXExpansionSelectExpr => w.out.extend([tag(k, 0) | UNIQUE, e.raw()]),
        }
        w.stack[mark..].reverse();
    }
}
