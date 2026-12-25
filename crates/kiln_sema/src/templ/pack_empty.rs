//! Static pack-length pre-check for pack expansions ([temp.variadic]/7,
//! WP-4387) and `NotReached` written-ref accounting for skipped empty
//! expansions (WP-4245 §3.1).
//!
//! When every unexpanded parameter pack named by a pattern is bound to an
//! empty pack (with no retained, partial, or dynamically evaluated packs and
//! no length mismatch), [temp.variadic]/7 produces zero elements without
//! substituting any non-pack operand (`void(typename T::X, Ts)...`,
//! `F2<typename T::X, Ts>...`, `(0 + ... + sizeof(F2<typename T::X, Ts>))`,
//! etc.). Checking the pattern's packs before probing avoids failing on a
//! non-pack operand placed before the pack, and reports a pack-length
//! mismatch before substituting an invalid non-pack operand (matching clang
//! and GCC).

use kiln_ast::expr::{
    Designator, ExprDeps, ExprKind, GenericControl, OffsetofComponent, TypeidOperand,
};
use kiln_ast::ids::RawId;
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::reflect::Reflectee;
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeFlags, TypeOfOperand,
    TypeView,
};
use kiln_ast::written_refs::{PatternNode, REF_DEPENDENT};
use kiln_ast::{ArgListId, DeclId, ExprId, NnsId, QualType, StmtId, TemplateNameId};
use kiln_source::Loc;

use crate::Sema;
use crate::templ::args::ArgLookup;
use crate::templ::pack::{PackName, PackOperand};
use crate::templ::subst::{DeclOrPack, Substituter};
use crate::templ::written::{WrittenKey, WrittenScope};

const MAX_WALK_DEPTH: u32 = 256;

/// One AST pattern node of a pack expansion.
#[derive(Clone, Copy)]
pub(crate) enum PackPattern {
    Type(QualType, Loc),
    ScopedType(QualType, Loc, WrittenScope),
    Expr(ExprId),
    Nns(NnsId, Loc),
    ScopedNns(NnsId, Loc, WrittenScope),
    TemplateName(TemplateNameId, Loc),
    Decl(DeclId),
}

/// Result of inspecting a pattern's unexpanded packs before probing.
pub(crate) enum PackPrecheck {
    /// Every unexpanded pack in the pattern is substituted to length 0, with
    /// no retained/partial/unknown packs and no length mismatch.
    Empty,
    /// Two substituted unexpanded packs in the pattern have different fixed
    /// lengths (and no pack is retained, partial, or unknown).
    Mismatch {
        first_len: u32,
        first_name: PackName,
        second_len: u32,
        second_name: PackName,
        loc: Loc,
    },
    /// Non-empty, retained, partial, unknown, or pack-less: run the normal
    /// probe-and-expand path. The length, when every pack is substituted and
    /// all have the same one, with the first pack's name.
    Run(Option<(u32, PackName)>),
}

pub(crate) enum PackHit {
    TemplateParm { depth: u16, index: u16, decl: Option<DeclId>, loc: Loc },
    LocalPack { decl: DeclId, loc: Loc },
    KeptOuter { len: u32, name: PackName, loc: Loc },
}

#[derive(Default)]
pub(crate) struct PackCollector {
    pub(crate) hits: Vec<PackHit>,
    pub(crate) unknown: bool,
    /// Take the packs a lambda-expression's body and captures name, instead
    /// of giving up at it ([`Substituter::unreached_packs`]).
    pub(crate) lambdas: bool,
}

impl Substituter<'_, '_, '_> {
    /// Whether the pattern names one template parameter pack and nothing
    /// else that it expands.
    pub(crate) fn expands_one_pack(&self, patterns: &[PackPattern]) -> bool {
        let mut col = PackCollector::default();
        for &pat in patterns {
            match pat {
                PackPattern::Type(q, loc) => self.sema.collect_type_packs(q, loc, &mut col, 0),
                PackPattern::Expr(e) => self.sema.collect_expr_packs(e, &mut col, 0),
                _ => return false,
            }
        }
        let at = |h: &PackHit| match *h {
            PackHit::TemplateParm { depth, index, .. } => Some((depth, index)),
            _ => None,
        };
        !col.unknown
            && col.hits.first().is_some_and(|f| at(f).is_some())
            && col.hits.iter().all(|h| at(h) == at(&col.hits[0]))
    }

    /// Pre-checks the unexpanded packs of `patterns` before substituting the
    /// pattern (WP-4387).
    pub(crate) fn precheck_patterns(&mut self, patterns: &[PackPattern]) -> PackPrecheck {
        self.check_packs(patterns, false)
    }

    /// The packs of `patterns` after a probe that succeeded without reaching
    /// one: a failed requirement in front of them settled the value of a
    /// requires-expression ([expr.prim.req.general]/5), or a constexpr if
    /// discarded the branch that names them in a lambda-expression's body.
    /// The pattern still is expanded, once per element ([temp.variadic]/8).
    pub(crate) fn unreached_packs(&mut self, patterns: &[PackPattern]) -> PackPrecheck {
        self.check_packs(patterns, true)
    }

    fn check_packs(&mut self, patterns: &[PackPattern], lambdas: bool) -> PackPrecheck {
        if patterns.is_empty() {
            return PackPrecheck::Run(None);
        }
        let mut col = PackCollector { lambdas, ..PackCollector::default() };
        for &pat in patterns {
            match pat {
                PackPattern::Type(q, loc) | PackPattern::ScopedType(q, loc, _) => {
                    self.sema.collect_type_packs(q, loc, &mut col, 0);
                }
                PackPattern::Expr(e) => self.sema.collect_expr_packs(e, &mut col, 0),
                PackPattern::Nns(n, loc) | PackPattern::ScopedNns(n, loc, _) => {
                    self.sema.collect_nns_packs(n, loc, &mut col, 0);
                }
                PackPattern::TemplateName(tn, loc) => {
                    self.sema.collect_template_name_packs(tn, loc, &mut col, 0);
                }
                PackPattern::Decl(_) => {}
            }
            if col.unknown {
                return PackPrecheck::Run(None);
            }
        }
        if col.hits.is_empty() {
            return PackPrecheck::Run(None);
        }
        let mut first: Option<(u32, PackName)> = None;
        let mut mismatch: Option<(u32, PackName, u32, PackName, Loc)> = None;
        for hit in col.hits {
            let (len, name, loc) = match hit {
                PackHit::TemplateParm { depth, index, decl, loc } => {
                    if self.partial_pack == Some((depth, index)) {
                        return PackPrecheck::Run(None);
                    }
                    match self.lookup(depth, index) {
                        ArgLookup::Arg(a) => match a.view() {
                            ArgView::Pack(l) => {
                                let len = u32::try_from(self.sema.ast.types.args(l).len())
                                    .unwrap_or(u32::MAX);
                                (len, self.parm_pack_name(decl), loc)
                            }
                            _ => return PackPrecheck::Run(None),
                        },
                        ArgLookup::Retain(_) | ArgLookup::Missing => {
                            return PackPrecheck::Run(None);
                        }
                    }
                }
                PackHit::LocalPack { decl, loc } => {
                    if self.failed_locals.contains(&decl) {
                        return PackPrecheck::Run(None);
                    }
                    if !self.locals.contains_key(&decl)
                        && !self.enclosing_locals_seeded
                        && !self.enclosing_fns.is_empty()
                    {
                        self.maybe_seed_enclosing_locals(decl);
                    }
                    match self.locals.get(&decl).copied() {
                        Some(DeclOrPack::Pack(l)) => {
                            let len = u32::try_from(self.sema.ast.lists.len(l)).unwrap_or(u32::MAX);
                            let name =
                                PackName { name: self.sema.decl_name(decl), ..PackName::default() };
                            (len, name, loc)
                        }
                        Some(DeclOrPack::Decl(_)) | None => return PackPrecheck::Run(None),
                    }
                }
                PackHit::KeptOuter { len, name, loc } => (len, name, loc),
            };
            match &first {
                None => first = Some((len, name)),
                Some((first_len, first_name)) => {
                    if *first_len != len && mismatch.is_none() {
                        mismatch = Some((*first_len, first_name.clone(), len, name, loc));
                    }
                }
            }
        }
        if let Some((first_len, first_name, second_len, second_name, loc)) = mismatch {
            return PackPrecheck::Mismatch { first_len, first_name, second_len, second_name, loc };
        }
        match first {
            Some((0, _)) => PackPrecheck::Empty,
            known => PackPrecheck::Run(known),
        }
    }
}

impl Sema<'_, '_> {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn collect_type_packs(
        &self,
        q: QualType,
        loc: Loc,
        col: &mut PackCollector,
        depth: u32,
    ) {
        if col.unknown {
            return;
        }
        if depth > MAX_WALK_DEPTH {
            col.unknown = true;
            return;
        }
        if !self.has_unexpanded_pack(q) {
            return;
        }
        let t = &self.ast.types;
        let d = depth + 1;
        match t.view(q.ty()) {
            // Inner `PackExpansion` expands its own packs.
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::UnresolvedUsing(_)
            | TypeView::PackExpansion { .. } => {}
            TypeView::Record(_) | TypeView::Enum(_) => {
                // Dependent local/closure record carrying an unexpanded pack.
                col.unknown = true;
            }
            TypeView::TemplateTypeParm(decl) => {
                if let Some(info) = self.ast.template_parm(decl)
                    && info.pack
                {
                    col.hits.push(PackHit::TemplateParm {
                        depth: info.depth,
                        index: info.index,
                        decl: Some(decl),
                        loc,
                    });
                }
            }
            TypeView::CanonTemplateTypeParm { depth: pd, index, pack } => {
                if pack {
                    col.hits.push(PackHit::TemplateParm {
                        depth: u16::try_from(pd).unwrap_or(u16::MAX),
                        index: u16::try_from(index).unwrap_or(u16::MAX),
                        decl: None,
                        loc,
                    });
                }
            }
            TypeView::SubstTemplateTypeParm { replacement, .. } => {
                self.collect_type_packs(replacement, loc, col, d);
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => {
                let len = u32::try_from(t.args(pack).len()).unwrap_or(u32::MAX);
                col.hits.push(PackHit::KeptOuter { len, name: PackName::outer(), loc });
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::InjectedClassName { injected: x, .. } => {
                self.collect_type_packs(x, loc, col, d);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.collect_type_packs(QualType::unqual(base), loc, col, d);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.collect_nns_packs(n, loc, col, d);
                }
                self.collect_type_packs(named, loc, col, d);
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.collect_expr_packs(e, col, d);
                }
            }
            TypeView::DependentBitInt { width, .. } => {
                self.collect_operand_packs(width, col, d);
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.collect_type_packs(elem, loc, col, d);
                if let Some(e) = size_expr {
                    self.collect_expr_packs(e, col, d);
                }
            }
            TypeView::ConstantArray(a) => {
                self.collect_type_packs(a.elem, loc, col, d);
                if let Some(size) = t.inst_bound(&a) {
                    self.collect_expr_packs(size, col, d);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.collect_type_packs(elem, loc, col, d);
                self.collect_expr_packs(size, col, d);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.collect_type_packs(elem, loc, col, d);
                self.collect_operand_packs(size, col, d);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.collect_type_packs(QualType::unqual(class), loc, col, d);
                self.collect_type_packs(pointee, loc, col, d);
            }
            TypeView::Function(p) => {
                self.collect_type_packs(p.ret(), loc, col, d);
                for &x in t.params(&p) {
                    self.collect_type_packs(x, loc, col, d);
                }
                match t.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => self.collect_expr_packs(expr, col, d),
                    ExcSpec::DependentNoexcept(pr) => {
                        self.collect_operand_packs(ExprOperand::Profile(pr), col, d);
                    }
                    ExcSpec::Dynamic(l) => {
                        for &x in t.type_list_types(l) {
                            self.collect_type_packs(x, loc, col, d);
                        }
                    }
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::NothrowAttr
                    | ExcSpec::DynamicNone
                    | ExcSpec::BasicNoexcept
                    | ExcSpec::Deferred(_) => {}
                }
            }
            TypeView::DependentName { nns, .. } => {
                self.collect_nns_packs(nns, loc, col, d);
            }
            TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                self.collect_template_name_packs(name, loc, col, d);
                self.collect_arg_list_packs(args, loc, col, d);
                if alias
                    && let Some(u) = underlying
                    && self.has_unexpanded_pack(u)
                {
                    self.collect_type_packs(u, loc, col, d);
                }
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.collect_nns_packs(nns, loc, col, d);
                self.collect_arg_list_packs(args, loc, col, d);
            }
            TypeView::PackIndexing { index, selected, .. } => {
                if let Some(s) = selected {
                    self.collect_type_packs(s, loc, col, d);
                } else {
                    // `pattern` is expanded by the pack-indexing itself;
                    // `index` may name an outer pack.
                    self.collect_operand_packs(index, col, d);
                }
            }
            TypeView::Decltype { expr, .. } => {
                self.collect_expr_packs(expr, col, d);
            }
            TypeView::DependentDecltype(pr) => {
                self.collect_operand_packs(ExprOperand::Profile(pr), col, d);
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.collect_expr_packs(e, col, d),
                TypeOfOperand::Type(x) => self.collect_type_packs(x, loc, col, d),
                TypeOfOperand::Profile(pr) => {
                    self.collect_operand_packs(ExprOperand::Profile(pr), col, d);
                }
            },
            TypeView::Auto { deduced, concept, args, .. } => {
                if let Some(x) = deduced {
                    self.collect_type_packs(x, loc, col, d);
                    return;
                }
                if let Some(c) = concept
                    && self.is_pack_decl(c)
                    && let Some(info) = self.ast.template_parm(c)
                {
                    col.hits.push(PackHit::TemplateParm {
                        depth: info.depth,
                        index: info.index,
                        decl: Some(c),
                        loc,
                    });
                }
                if let Some(l) = args {
                    self.collect_arg_list_packs(l, loc, col, d);
                }
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.collect_template_name_packs(name, loc, col, d);
                if let Some(x) = deduced {
                    self.collect_type_packs(x, loc, col, d);
                }
            }
            TypeView::Splice { .. } => {
                col.unknown = true;
            }
        }
    }

    fn collect_operand_packs(&self, op: ExprOperand, col: &mut PackCollector, depth: u32) {
        match op {
            ExprOperand::Expr(e) => self.collect_expr_packs(e, col, depth),
            ExprOperand::Profile(pr) => match self.ast.types.profile_expr(pr) {
                Some(e) => self.collect_expr_packs(e, col, depth),
                None => col.unknown = true,
            },
        }
    }

    pub(crate) fn collect_template_name_packs(
        &self,
        tn: TemplateNameId,
        loc: Loc,
        col: &mut PackCollector,
        depth: u32,
    ) {
        if col.unknown {
            return;
        }
        if depth > MAX_WALK_DEPTH {
            col.unknown = true;
            return;
        }
        let d = depth + 1;
        match self.ast.types.template_name_view(tn) {
            TemplateName::Template(decl) => {
                if self.is_pack_decl(decl)
                    && let Some(info) = self.ast.template_parm(decl)
                {
                    col.hits.push(PackHit::TemplateParm {
                        depth: info.depth,
                        index: info.index,
                        decl: Some(decl),
                        loc,
                    });
                }
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                self.collect_nns_packs(nns, loc, col, d);
                self.collect_template_name_packs(underlying, loc, col, d);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.collect_nns_packs(nns, loc, col, d);
            }
            TemplateName::TemplateTemplateParm { decl, depth: pd, index, pack } => {
                if pack {
                    col.hits.push(PackHit::TemplateParm {
                        depth: u16::try_from(pd).unwrap_or(u16::MAX),
                        index: u16::try_from(index).unwrap_or(u16::MAX),
                        decl: Some(decl),
                        loc,
                    });
                }
            }
            TemplateName::CanonTemplateTemplateParm { depth: pd, index, pack } => {
                if pack {
                    col.hits.push(PackHit::TemplateParm {
                        depth: u16::try_from(pd).unwrap_or(u16::MAX),
                        index: u16::try_from(index).unwrap_or(u16::MAX),
                        decl: None,
                        loc,
                    });
                }
            }
            TemplateName::SubstTemplateTemplateParm { replacement, .. } => {
                self.collect_template_name_packs(replacement, loc, col, d);
            }
            TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
                let len = u32::try_from(self.ast.types.args(args).len()).unwrap_or(u32::MAX);
                col.hits.push(PackHit::KeptOuter { len, name: PackName::outer(), loc });
            }
            TemplateName::Using { underlying, .. } => {
                self.collect_template_name_packs(underlying, loc, col, d);
            }
            TemplateName::Overloaded(_) => {}
            TemplateName::Splice { .. } | TemplateName::SpliceProfile(_) => {
                col.unknown = true;
            }
        }
    }

    fn collect_arg_list_packs(&self, l: ArgListId, loc: Loc, col: &mut PackCollector, depth: u32) {
        for &a in self.ast.types.args(l) {
            self.collect_arg_packs(a, loc, col, depth);
            if col.unknown {
                return;
            }
        }
    }

    fn collect_arg_packs(&self, a: TemplateArg, loc: Loc, col: &mut PackCollector, depth: u32) {
        if col.unknown {
            return;
        }
        if depth > MAX_WALK_DEPTH {
            col.unknown = true;
            return;
        }
        let d = depth + 1;
        match a.view() {
            ArgView::Null | ArgView::Value { .. } | ArgView::TemplateExpansion { .. } => {}
            ArgView::Type(q) => self.collect_type_packs(q, loc, col, d),
            ArgView::Template(tn) => self.collect_template_name_packs(tn, loc, col, d),
            ArgView::Expr { expr, .. } => self.collect_expr_packs(expr, col, d),
            ArgView::Profile(pr) => {
                self.collect_operand_packs(ExprOperand::Profile(pr), col, d);
            }
            ArgView::Pack(l) => self.collect_arg_list_packs(l, loc, col, d),
        }
    }

    fn collect_nns_packs(&self, n: NnsId, loc: Loc, col: &mut PackCollector, depth: u32) {
        if col.unknown {
            return;
        }
        if depth > MAX_WALK_DEPTH {
            col.unknown = true;
            return;
        }
        let t = &self.ast.types;
        if !t.nns_flags(n).contains(TypeFlags::UNEXPANDED_PACK) {
            return;
        }
        let d = depth + 1;
        match t.nns_view(n) {
            Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. } => {}
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.collect_nns_packs(p, loc, col, d);
                }
                self.collect_type_packs(ty, loc, col, d);
            }
            Nns::Identifier { prefix, .. } => {
                if let Some(p) = prefix {
                    self.collect_nns_packs(p, loc, col, d);
                }
            }
            Nns::Splice(e) => self.collect_expr_packs(e, col, d),
        }
    }

    fn collect_name_packs(&self, name: DeclName, loc: Loc, col: &mut PackCollector, depth: u32) {
        match self.ast.names.view(name) {
            DeclNameView::Conversion(t) => self.collect_type_packs(t, loc, col, depth + 1),
            DeclNameView::Constructor(t) | DeclNameView::Destructor(t) => {
                self.collect_type_packs(QualType::unqual(t), loc, col, depth + 1);
            }
            DeclNameView::Empty
            | DeclNameView::Identifier(_)
            | DeclNameView::Operator(_)
            | DeclNameView::LiteralOperator(_)
            | DeclNameView::DeductionGuide(_) => {}
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn collect_expr_packs(&self, e: ExprId, col: &mut PackCollector, depth: u32) {
        if col.unknown {
            return;
        }
        if depth > MAX_WALK_DEPTH {
            col.unknown = true;
            return;
        }
        let ex = &self.ast.exprs;
        let n = ex.get(e);
        if !n.deps().contains(ExprDeps::UNEXPANDED_PACK) {
            return;
        }
        let loc = n.loc();
        let d = depth + 1;
        match n.kind() {
            ExprKind::PackExpansionExpr | ExprKind::SizeOfPackExpr => return,
            ExprKind::CXXFoldExpr => {
                let lhs = ExprId::from_raw(n.a());
                let rhs = ExprId::from_raw(n.b());
                let lhs_pack =
                    lhs.is_some_and(|x| ex.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
                let rhs_pack =
                    rhs.is_some_and(|x| ex.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
                if lhs_pack && rhs_pack {
                    // Binary fold whose init also names an outer pack.
                    col.unknown = true;
                }
                return;
            }
            ExprKind::PackIndexingExpr => {
                // Only the index can name an outer pack.
                if let Some(idx) = ExprId::from_raw(n.b()) {
                    self.collect_expr_packs(idx, col, d);
                }
                return;
            }
            ExprKind::SubstNonTypeTemplateParmPackExpr => {
                let l = ex.subst_pack_args(e);
                let len = u32::try_from(self.ast.types.args(l).len()).unwrap_or(u32::MAX);
                col.hits.push(PackHit::KeptOuter { len, name: PackName::outer(), loc });
                return;
            }
            ExprKind::FunctionParmPackExpr => {
                let decl = ex.parm_pack_parameter(e);
                let l = ex.parm_pack_params(e);
                let len = u32::try_from(self.ast.lists.len(l)).unwrap_or(u32::MAX);
                let name =
                    PackName { name: self.decl_name(decl), outer: true, ..PackName::default() };
                col.hits.push(PackHit::KeptOuter { len, name, loc });
                return;
            }
            ExprKind::LambdaExpr if col.lambdas => {
                for decl in self.unexpanded_packs(PackOperand::Expr(e)) {
                    col.hits.push(match self.ast.template_parm(decl) {
                        Some(info) => PackHit::TemplateParm {
                            depth: info.depth,
                            index: info.index,
                            decl: Some(decl),
                            loc,
                        },
                        None => PackHit::LocalPack { decl, loc },
                    });
                }
                return;
            }
            ExprKind::IntegerPackExpr
            | ExprKind::LambdaExpr
            | ExprKind::StmtExpr
            | ExprKind::CXXSpliceExpr
            | ExprKind::CXXExpansionSelectExpr => {
                col.unknown = true;
                return;
            }
            ExprKind::DeclRefExpr => {
                let decl = ex.decl(e);
                if self.is_pack_decl(decl) {
                    if let Some(info) = self.ast.template_parm(decl) {
                        col.hits.push(PackHit::TemplateParm {
                            depth: info.depth,
                            index: info.index,
                            decl: Some(decl),
                            loc,
                        });
                    } else {
                        col.hits.push(PackHit::LocalPack { decl, loc });
                    }
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(decl) = DeclId::from_raw(n.a())
                    && self.is_pack_decl(decl)
                    && let Some(info) = self.ast.template_parm(decl)
                {
                    col.hits.push(PackHit::TemplateParm {
                        depth: info.depth,
                        index: info.index,
                        decl: Some(decl),
                        loc,
                    });
                }
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.collect_arg_list_packs(args, loc, col, d);
                }
            }
            ExprKind::UnresolvedLookupExpr => {
                if let Some(decl) = self.var_ttp_ref(e)
                    && self.is_pack_decl(decl)
                    && let Some(info) = self.ast.template_parm(decl)
                {
                    col.hits.push(PackHit::TemplateParm {
                        depth: info.depth,
                        index: info.index,
                        decl: Some(decl),
                        loc,
                    });
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.collect_nns_packs(q, loc, col, d);
                }
                if ex.conv_written_type(e).is_none() {
                    self.collect_name_packs(self.ast.dependent_scope_ref_name(e), loc, col, d);
                }
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                if ex.conv_written_type(e).is_none() {
                    self.collect_name_packs(self.ast.dependent_member_name(e), loc, col, d);
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                self.collect_type_packs(ex.pseudo_destructor(e).2, loc, col, d);
            }
            ExprKind::CXXNewExpr => {
                self.collect_type_packs(ex.new_extra(e).allocated_ty, loc, col, d);
            }
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(t) = ex.typeid_operand(e) {
                    self.collect_type_packs(t, loc, col, d);
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = ex.trait_type_arg(e) {
                    self.collect_type_packs(t, loc, col, d);
                }
            }
            ExprKind::TypeTraitExpr => {
                for t in self.ast.lists.iter::<QualType>(ex.type_trait_args(e)) {
                    self.collect_type_packs(t, loc, col, d);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                self.collect_type_packs(ex.array_trait_type(e), loc, col, d);
                if let Some(dim) = ex.array_trait(e).dim {
                    self.collect_expr_packs(dim, col, d);
                }
            }
            ExprKind::OffsetOfExpr => {
                if let Some((t, comps)) = ex.offsetof_pattern(e) {
                    self.collect_type_packs(t, loc, col, d);
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            self.collect_expr_packs(index, col, d);
                        }
                    }
                }
            }
            ExprKind::VAArgExpr => {
                self.collect_type_packs(ex.va_arg(e).1, loc, col, d);
            }
            ExprKind::GenericSelectionExpr => {
                let lists = &self.ast.lists;
                if let GenericControl::Type(t, _) = ex.generic_control(e, lists) {
                    self.collect_type_packs(t, loc, col, d);
                }
                for a in ex.generic_assocs(e, lists) {
                    if let Some(t) = a.ty {
                        self.collect_type_packs(t, loc, col, d);
                    }
                }
            }
            ExprKind::CXXReflectExpr => match ex.reflect_operand(e) {
                Reflectee::Type(t) => self.collect_type_packs(t, loc, col, d),
                Reflectee::Decl(decl) => {
                    if self.is_pack_decl(decl) {
                        if let Some(info) = self.ast.template_parm(decl) {
                            col.hits.push(PackHit::TemplateParm {
                                depth: info.depth,
                                index: info.index,
                                decl: Some(decl),
                                loc,
                            });
                        } else {
                            col.hits.push(PackHit::LocalPack { decl, loc });
                        }
                    }
                }
                Reflectee::Template(tn) => self.collect_template_name_packs(tn, loc, col, d),
                _ => {}
            },
            ExprKind::RequiresExpr => {
                let Some(rq) = self.ast.requires_of(e) else { return };
                for p in self.ast.lists.iter::<DeclId>(rq.params) {
                    if let Some(t) = self.ast.decls.get(p).ty() {
                        self.collect_type_packs(t, loc, col, d);
                    }
                }
                for r in self.ast.templates.requirements(rq) {
                    match *r {
                        Requirement::Simple(x) | Requirement::Nested(x) => {
                            self.collect_expr_packs(x, col, d);
                        }
                        Requirement::Compound { expr, constraint, .. } => {
                            self.collect_expr_packs(expr, col, d);
                            if let Some(c) = constraint {
                                self.collect_expr_packs(c, col, d);
                            }
                        }
                        Requirement::Type(t, at) => self.collect_type_packs(t, at, col, d),
                    }
                }
                return;
            }
            k if k.is_cast() => {
                if let Some(t) = ex.cast_written_type(e) {
                    self.collect_type_packs(t, loc, col, d);
                }
            }
            _ => {}
        }
        if let Some(t) = ex.conv_written_type(e) {
            self.collect_type_packs(t, loc, col, d);
        }
        if let Some(&l) = self.ast.templates.expr_targs.get(e) {
            self.collect_arg_list_packs(l, loc, col, d);
        }
        if let Some(&q) = self.ast.templates.expr_nns.get(e) {
            self.collect_nns_packs(q, loc, col, d);
        }
        for k in ex.children(e, &self.ast.lists) {
            self.collect_expr_packs(k, col, d);
        }
        if n.kind() != ExprKind::DeclRefExpr {
            self.collect_type_packs(n.ty(), loc, col, d);
        }
    }
}

impl Substituter<'_, '_, '_> {
    /// Marks every dependent written reference inside `patterns` as not-reached
    /// on the active recording key scope (under `SuspendKind::EmptySweep`) and
    /// advances `written_used` past skipped occurrences.
    pub(crate) fn mark_empty_patterns_not_reached(&mut self, patterns: &[PackPattern]) {
        let need_keys =
            self.sema.ast.written_refs.subst_keys_on() && !self.sema.key_scopes.scopes.is_empty();
        if !need_keys
            && self.written_scope.is_none()
            && !patterns
                .iter()
                .any(|pat| matches!(pat, PackPattern::ScopedType(..) | PackPattern::ScopedNns(..)))
        {
            return;
        }
        if need_keys {
            self.sema.key_scope_suspend_empty_sweep();
        }
        for &pat in patterns {
            match pat {
                PackPattern::Type(q, loc) => self.mark_empty_type(q, loc, 0),
                PackPattern::ScopedType(q, loc, scope) => {
                    self.with_written_scope(scope, |s| s.mark_empty_type(q, loc, 0));
                }
                PackPattern::Expr(e) => self.mark_empty_expr(e, 0),
                PackPattern::Nns(n, loc) => self.mark_empty_nns(n, loc, 0),
                PackPattern::ScopedNns(n, loc, scope) => {
                    self.with_written_scope(scope, |s| s.mark_empty_nns(n, loc, 0));
                }
                PackPattern::TemplateName(tn, loc) => self.mark_empty_template_name(tn, loc, 0),
                PackPattern::Decl(d) => {
                    if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Decl(d))
                    {
                        self.sema.key_scope_mark_empty_sweep(w);
                    }
                }
            }
        }
        if need_keys {
            self.sema.key_scope_resume();
        }
    }

    fn mark_empty_type_node(&mut self, q: QualType, loc: Loc) {
        let base = q.without_quals();
        let at = self.written(WrittenKey::Type(base), loc);
        if !self.sema.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let pat_at = self.pattern_loc(base, at);
        if self.guessed(pat_at) {
            return;
        }
        if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Type(base, pat_at)) {
            self.sema.key_scope_mark_empty_sweep(w);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn mark_empty_type(&mut self, q: QualType, loc: Loc, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let flags = self.sema.ast.types.qflags(q);
        if !flags.intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK) {
            return;
        }
        let d = depth + 1;
        let view = self.sema.ast.types.view(q.ty());
        match view {
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::Record(_)
            | TypeView::Enum(_)
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParmPack { .. } => {}
            TypeView::UnresolvedUsing(_) => {
                self.mark_empty_type_node(q, loc);
            }
            TypeView::SubstTemplateTypeParm { replacement, .. } => {
                self.mark_empty_type(replacement, loc, d);
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::InjectedClassName { injected: x, .. }
            | TypeView::PackExpansion { pattern: x, .. } => {
                self.mark_empty_type(x, loc, d);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.mark_empty_type(QualType::unqual(base), loc, d);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.mark_empty_nns(n, loc, d);
                }
                self.mark_empty_type(named, loc, d);
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.mark_empty_expr(e, d);
                }
            }
            TypeView::DependentBitInt { width, .. } => {
                self.mark_empty_operand(width, d);
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.mark_empty_type(elem, loc, d);
                if let Some(e) = size_expr {
                    self.mark_empty_expr(e, d);
                }
            }
            TypeView::ConstantArray(a) => {
                let bound = self.sema.ast.types.inst_bound(&a);
                self.mark_empty_type(a.elem, loc, d);
                if let Some(size) = bound {
                    self.mark_empty_expr(size, d);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.mark_empty_type(elem, loc, d);
                self.mark_empty_expr(size, d);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.mark_empty_type(elem, loc, d);
                self.mark_empty_operand(size, d);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.mark_empty_type(pointee, loc, d);
                self.mark_empty_type(QualType::unqual(class), loc, d);
            }
            TypeView::Function(p) => {
                let params: Vec<QualType> = self.sema.ast.types.params(&p).to_vec();
                let exc = self.sema.ast.types.exc_spec(&p);
                self.mark_empty_type(p.ret(), loc, d);
                for x in params {
                    self.mark_empty_type(x, loc, d);
                }
                match exc {
                    ExcSpec::NoexceptExpr { expr, .. } => self.mark_empty_expr(expr, d),
                    ExcSpec::DependentNoexcept(pr) => {
                        self.mark_empty_operand(ExprOperand::Profile(pr), d);
                    }
                    ExcSpec::Dynamic(l) => {
                        let tys: Vec<QualType> = self.sema.ast.types.type_list_types(l).to_vec();
                        for x in tys {
                            self.mark_empty_type(x, loc, d);
                        }
                    }
                    _ => {}
                }
            }
            TypeView::DependentName { nns, .. } => {
                self.mark_empty_nns(nns, loc, d);
                self.mark_empty_type_node(q, loc);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.mark_empty_template_name(name, loc, d);
                self.mark_empty_args(args, loc, d);
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.mark_empty_nns(nns, loc, d);
                self.mark_empty_args(args, loc, d);
                self.mark_empty_type_node(q, loc);
            }
            TypeView::PackIndexing { pattern, index, selected } => {
                if let Some(s) = selected {
                    self.mark_empty_type(s, loc, d);
                } else {
                    self.mark_empty_type(pattern, loc, d);
                    self.mark_empty_operand(index, d);
                }
            }
            TypeView::Decltype { expr, .. } => {
                self.mark_empty_expr(expr, d);
            }
            TypeView::DependentDecltype(pr) => {
                self.mark_empty_operand(ExprOperand::Profile(pr), d);
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.mark_empty_expr(e, d),
                TypeOfOperand::Type(x) => self.mark_empty_type(x, loc, d),
                TypeOfOperand::Profile(pr) => {
                    self.mark_empty_operand(ExprOperand::Profile(pr), d);
                }
            },
            TypeView::Auto { deduced, args, .. } => {
                if let Some(x) = deduced {
                    self.mark_empty_type(x, loc, d);
                    return;
                }
                if let Some(l) = args {
                    self.mark_empty_args(l, loc, d);
                }
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.mark_empty_template_name(name, loc, d);
                if let Some(x) = deduced {
                    self.mark_empty_type(x, loc, d);
                }
            }
            TypeView::Splice { operand, designated } => {
                self.mark_empty_operand(operand, d);
                if let Some(x) = designated {
                    self.mark_empty_type(x, loc, d);
                }
            }
        }
    }

    fn mark_empty_operand(&mut self, op: ExprOperand, depth: u32) {
        let e = match op {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(pr) => self.sema.ast.types.profile_expr(pr),
        };
        if let Some(e) = e {
            self.mark_empty_expr(e, depth);
        }
    }

    fn mark_empty_template_name(&mut self, tn: TemplateNameId, loc: Loc, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let d = depth + 1;
        match self.sema.ast.types.template_name_view(tn) {
            TemplateName::Qualified { nns, underlying, .. } => {
                self.mark_empty_nns(nns, loc, d);
                self.mark_empty_template_name(underlying, loc, d);
            }
            TemplateName::DependentIdentifier { nns, .. } => {
                self.mark_empty_nns(nns, loc, d);
                if self.sema.ast.written_refs.has_pattern_nodes()
                    && self.sema.templ.written_locs.contains_key(&WrittenKey::Template(tn))
                {
                    let at = self.template_name_loc(tn, loc);
                    if !self.guessed(at)
                        && let Some(w) =
                            self.sema.ast.written_refs.pattern_entry(PatternNode::Template(tn, at))
                    {
                        self.sema.key_scope_mark_empty_sweep(w);
                    }
                }
            }
            TemplateName::DependentOperator { nns, .. } => {
                self.mark_empty_nns(nns, loc, d);
            }
            TemplateName::SubstTemplateTemplateParm { replacement, .. }
            | TemplateName::Using { underlying: replacement, .. } => {
                self.mark_empty_template_name(replacement, loc, d);
            }
            TemplateName::Splice { expr, .. } => {
                self.mark_empty_expr(expr, d);
            }
            TemplateName::SpliceProfile(pr) => {
                self.mark_empty_operand(ExprOperand::Profile(pr), d);
            }
            TemplateName::Template(_)
            | TemplateName::TemplateTemplateParm { .. }
            | TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. }
            | TemplateName::Overloaded(_) => {}
        }
    }

    fn mark_empty_args(&mut self, l: ArgListId, loc: Loc, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let args: Vec<TemplateArg> = self.sema.ast.types.args(l).to_vec();
        let d = depth + 1;
        for a in args {
            match a.view() {
                ArgView::Null | ArgView::Value { .. } => {}
                ArgView::Type(q) => self.mark_empty_type(q, loc, d),
                ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                    self.mark_empty_template_name(tn, loc, d);
                }
                ArgView::Expr { expr, .. } => self.mark_empty_expr(expr, d),
                ArgView::Profile(pr) => self.mark_empty_operand(ExprOperand::Profile(pr), d),
                ArgView::Pack(inner) => self.mark_empty_args(inner, loc, d),
            }
        }
    }

    fn mark_empty_nns(&mut self, n: NnsId, loc: Loc, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let d = depth + 1;
        match self.sema.ast.types.nns_view(n) {
            Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. } => {}
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.mark_empty_nns(p, loc, d);
                }
                self.mark_empty_type(ty, loc, d);
            }
            Nns::Identifier { prefix, .. } => {
                if let Some(p) = prefix {
                    self.mark_empty_nns(p, loc, d);
                }
            }
            Nns::Splice(e) => self.mark_empty_expr(e, d),
        }
    }

    fn mark_empty_name(&mut self, name: DeclName, loc: Loc, depth: u32) {
        match self.sema.ast.names.view(name) {
            DeclNameView::Conversion(t) => self.mark_empty_type(t, loc, depth + 1),
            DeclNameView::Constructor(t) | DeclNameView::Destructor(t) => {
                self.mark_empty_type(QualType::unqual(t), loc, depth + 1);
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_lines)]
    fn mark_empty_expr(&mut self, e: ExprId, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Expr(e)) {
            self.sema.key_scope_mark_empty_sweep(w);
        }
        if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Oper(e, 0)) {
            self.sema.key_scope_mark_empty_sweep(w);
        }
        if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Oper(e, 1)) {
            self.sema.key_scope_mark_empty_sweep(w);
        }
        let n = *self.sema.ast.exprs.get(e);
        let loc = n.loc();
        let d = depth + 1;
        match n.kind() {
            ExprKind::DesignatedInitExpr => {
                let ds: Vec<Designator> = self.sema.ast.exprs.designators(e).to_vec();
                for desig in ds {
                    if let Designator::Field { loc: dloc, .. } = desig
                        && let Some(w) = self.sema.ast.written_refs.designator_at(dloc)
                        && self.sema.ast.written_refs.get(w).flags & REF_DEPENDENT != 0
                    {
                        self.sema.key_scope_mark_empty_sweep(w);
                    }
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    let from = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
                    self.written_expr_scope_from(e, (loc, from), |s| s.mark_empty_nns(q, loc, d));
                }
                if self.sema.ast.exprs.conv_written_type(e).is_none() {
                    let name = self.sema.ast.dependent_scope_ref_name(e);
                    self.written_expr_scope(e, loc, |s| s.mark_empty_name(name, loc, d));
                }
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                if self.sema.ast.exprs.conv_written_type(e).is_none() {
                    let name = self.sema.ast.dependent_member_name(e);
                    self.written_expr_scope(e, loc, |s| s.mark_empty_name(name, loc, d));
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_args(args, loc, d));
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                let ty = self.sema.ast.exprs.pseudo_destructor(e).2;
                self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
            }
            ExprKind::CXXNewExpr => {
                let ty = self.sema.ast.exprs.new_extra(e).allocated_ty;
                self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
            }
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(ty) = self.sema.ast.exprs.typeid_operand(e) {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(ty) = self.sema.ast.exprs.trait_type_arg(e) {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                }
            }
            ExprKind::TypeTraitExpr => {
                let tys: Vec<QualType> = self
                    .sema
                    .ast
                    .lists
                    .iter::<QualType>(self.sema.ast.exprs.type_trait_args(e))
                    .collect();
                self.written_expr_scope(e, loc, |s| {
                    for ty in tys {
                        s.mark_empty_type(ty, loc, d);
                    }
                });
            }
            ExprKind::ArrayTypeTraitExpr => {
                let ty = self.sema.ast.exprs.array_trait_type(e);
                let dim = self.sema.ast.exprs.array_trait(e).dim;
                self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                if let Some(dim) = dim {
                    self.mark_empty_expr(dim, d);
                }
            }
            ExprKind::OffsetOfExpr => {
                if let Some((ty, comps)) = self.sema.ast.exprs.offsetof_pattern(e) {
                    let idxs: Vec<ExprId> = comps
                        .iter()
                        .filter_map(|c| match *c {
                            OffsetofComponent::Index { index, .. } => Some(index),
                            OffsetofComponent::Field { .. } => None,
                        })
                        .collect();
                    self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                    for idx in idxs {
                        self.mark_empty_expr(idx, d);
                    }
                }
            }
            ExprKind::VAArgExpr => {
                let ty = self.sema.ast.exprs.va_arg(e).1;
                self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
            }
            ExprKind::GenericSelectionExpr => {
                let ctrl_ty = match self.sema.ast.exprs.generic_control(e, &self.sema.ast.lists) {
                    GenericControl::Type(t, at) => Some((t, at)),
                    GenericControl::Expr(_) => None,
                };
                let assoc_tys: Vec<(QualType, Loc)> = self
                    .sema
                    .ast
                    .exprs
                    .generic_assocs(e, &self.sema.ast.lists)
                    .into_iter()
                    .filter_map(|a| a.ty.map(|t| (t, a.ty_loc)))
                    .collect();
                if let Some((t, at)) = ctrl_ty {
                    self.written_expr_scope(e, at, |s| s.mark_empty_type(t, at, d));
                }
                for (t, at) in assoc_tys {
                    self.written_expr_scope(e, at, |s| s.mark_empty_type(t, at, d));
                }
            }
            ExprKind::CXXReflectExpr => match self.sema.ast.exprs.reflect_operand(e) {
                Reflectee::Type(ty) => {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                }
                Reflectee::Template(tn) => {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_template_name(tn, loc, d));
                }
                _ => {}
            },
            ExprKind::CXXSpliceExpr => {
                if let Some(l) = self.sema.ast.exprs.splice_template_args(e) {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_args(l, loc, d));
                }
            }
            ExprKind::RequiresExpr => {
                let Some(rq) = self.sema.ast.requires_of(e).copied() else { return };
                let params: Vec<(QualType, Loc)> = self
                    .sema
                    .ast
                    .lists
                    .iter::<DeclId>(rq.params)
                    .filter_map(|p| {
                        let dn = self.sema.ast.decls.get(p);
                        dn.ty().map(|t| (t, dn.loc()))
                    })
                    .collect();
                for (t, at) in params {
                    self.written_expr_scope(e, at, |s| s.mark_empty_type(t, at, d));
                }
                let reqs: Vec<Requirement> = self.sema.ast.templates.requirements(&rq).to_vec();
                for r in reqs {
                    match r {
                        Requirement::Simple(x) | Requirement::Nested(x) => {
                            self.mark_empty_expr(x, d);
                        }
                        Requirement::Compound { expr, constraint, .. } => {
                            self.mark_empty_expr(expr, d);
                            if let Some(c) = constraint {
                                self.mark_empty_expr(c, d);
                            }
                        }
                        Requirement::Type(t, at) => {
                            let scope = WrittenScope::after(at);
                            self.with_written_scope(scope, |s| s.mark_empty_type(t, at, d));
                        }
                    }
                }
                return;
            }
            ExprKind::LambdaExpr => {
                let id = self.sema.ast.exprs.lambda_id(e);
                let l = self.sema.ast.exprs.lambdas.get(id);
                let call_op = l.call_op;
                let body = l.body;
                let inits: Vec<ExprId> = l
                    .inits
                    .map(|xs| self.sema.ast.lists.iter::<ExprId>(xs).collect())
                    .unwrap_or_default();
                for init in inits {
                    self.mark_empty_expr(init, d);
                }
                if let Some(op) = call_op {
                    let op_loc = self.sema.ast.decls.get(op).loc();
                    if let Some(ty) = self.sema.ast.decls.get(op).ty() {
                        self.written_expr_scope(e, op_loc, |s| s.mark_empty_type(ty, op_loc, d));
                    }
                }
                if let Some(body) = body {
                    self.mark_empty_stmt(body, d);
                }
                return;
            }
            ExprKind::StmtExpr => {
                let body = self.sema.ast.exprs.stmt_expr_body(e);
                self.mark_empty_stmt(body, d);
                return;
            }
            ExprKind::PackIndexingExpr => {
                if let Some(p) = ExprId::from_raw(n.a()) {
                    self.mark_empty_expr(p, d);
                }
                if let Some(idx) = ExprId::from_raw(n.b()) {
                    self.mark_empty_expr(idx, d);
                }
                return;
            }
            ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::CXXParenListInitExpr => {
                self.written_expr_scope(e, loc, |s| s.mark_empty_type(n.ty(), loc, d));
            }
            k if k.is_cast() => {
                if let Some(ty) = self.sema.ast.exprs.cast_written_type(e) {
                    self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
                }
            }
            _ => {}
        }
        if let Some(ty) = self.sema.ast.exprs.conv_written_type(e) {
            self.written_expr_scope(e, loc, |s| s.mark_empty_type(ty, loc, d));
        }
        if let Some(q) = self.sema.ast.templates.expr_nns.get(e).copied() {
            let from = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
            self.written_expr_scope_from(e, (loc, from), |s| s.mark_empty_nns(q, loc, d));
        }
        if let Some(l) = self.sema.ast.templates.expr_targs.get(e).copied() {
            self.written_expr_scope(e, loc, |s| s.mark_empty_args(l, loc, d));
        }
        let children = self.sema.ast.exprs.children(e, &self.sema.ast.lists);
        for k in children {
            self.mark_empty_expr(k, d);
        }
    }

    fn mark_empty_local_decl(&mut self, decl: DeclId, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        if let Some(w) = self.sema.ast.written_refs.pattern_entry(PatternNode::Decl(decl)) {
            self.sema.key_scope_mark_empty_sweep(w);
        }
        let dn = *self.sema.ast.decls.get(decl);
        let loc = dn.loc();
        let d = depth + 1;
        if let Some(ty) = dn.ty() {
            let scope = self.decl_written_scope(decl, loc);
            self.with_written_scope(scope, |s| s.mark_empty_type(ty, loc, d));
        }
        if let Some(init) = self.sema.ast.decls.var(decl).and_then(|v| v.init) {
            self.mark_empty_expr(init, d);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn mark_empty_stmt(&mut self, s: StmtId, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let d = depth + 1;
        let kind = self.sema.ast.stmts.get(s).kind();
        match kind {
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
            StmtKind::CompoundStmt => {
                let xs: Vec<StmtId> = self
                    .sema
                    .ast
                    .lists
                    .iter::<StmtId>(self.sema.ast.stmts.compound_body(s))
                    .collect();
                for c in xs {
                    self.mark_empty_stmt(c, d);
                }
            }
            StmtKind::DeclStmt => {
                let xs: Vec<DeclId> = self
                    .sema
                    .ast
                    .lists
                    .iter::<DeclId>(self.sema.ast.stmts.decl_stmt_decls(s))
                    .collect();
                for v in xs {
                    self.mark_empty_local_decl(v, d);
                }
            }
            StmtKind::ExprStmt => {
                let e = self.sema.ast.stmts.expr_stmt_expr(s);
                self.mark_empty_expr(e, d);
            }
            StmtKind::IfStmt => {
                let i = *self.sema.ast.stmts.if_data(s);
                if let Some(x) = i.init {
                    self.mark_empty_stmt(x, d);
                }
                if let Some(v) = i.cond_var {
                    self.mark_empty_local_decl(v, d);
                }
                if let Some(x) = i.cond {
                    self.mark_empty_expr(x, d);
                }
                if let Some(x) = i.then {
                    self.mark_empty_stmt(x, d);
                }
                if let Some(x) = i.els {
                    self.mark_empty_stmt(x, d);
                }
            }
            StmtKind::SwitchStmt => {
                let w = *self.sema.ast.stmts.switch_data(s);
                if let Some(x) = w.init {
                    self.mark_empty_stmt(x, d);
                }
                if let Some(v) = w.cond_var {
                    self.mark_empty_local_decl(v, d);
                }
                self.mark_empty_expr(w.cond, d);
                self.mark_empty_stmt(w.body, d);
            }
            StmtKind::CaseStmt => {
                let c = *self.sema.ast.stmts.case_data(s);
                self.mark_empty_expr(c.lhs, d);
                if let Some(x) = c.rhs {
                    self.mark_empty_expr(x, d);
                }
                self.mark_empty_stmt(c.sub, d);
            }
            StmtKind::DefaultStmt => {
                let sub = self.sema.ast.stmts.default_sub(s);
                self.mark_empty_stmt(sub, d);
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                let sub = self.sema.ast.stmts.sub_stmt(s);
                self.mark_empty_stmt(sub, d);
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *self.sema.ast.stmts.loop_data(s);
                if let Some(x) = l.init {
                    self.mark_empty_stmt(x, d);
                }
                if let Some(v) = l.cond_var {
                    self.mark_empty_local_decl(v, d);
                }
                if let Some(x) = l.cond {
                    self.mark_empty_expr(x, d);
                }
                if let Some(x) = l.inc {
                    self.mark_empty_expr(x, d);
                }
                if let Some(x) = l.body {
                    self.mark_empty_stmt(x, d);
                }
            }
            StmtKind::CXXForRangeStmt => {
                let r = *self.sema.ast.stmts.range_for_data(s);
                if let Some(x) = r.init {
                    self.mark_empty_stmt(x, d);
                }
                self.mark_empty_local_decl(r.range, d);
                if let Some(v) = r.begin {
                    self.mark_empty_local_decl(v, d);
                }
                if let Some(v) = r.end {
                    self.mark_empty_local_decl(v, d);
                }
                if let Some(x) = r.cond {
                    self.mark_empty_expr(x, d);
                }
                if let Some(x) = r.inc {
                    self.mark_empty_expr(x, d);
                }
                self.mark_empty_local_decl(r.loop_var, d);
                self.mark_empty_stmt(r.body, d);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *self.sema.ast.stmts.expansion_data(s);
                if let Some(i) = x.init {
                    self.mark_empty_stmt(i, d);
                }
                let es: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(x.exprs).collect();
                for e in es {
                    self.mark_empty_expr(e, d);
                }
                if let Some(e) = x.range_init {
                    self.mark_empty_expr(e, d);
                }
                self.mark_empty_local_decl(x.decl, d);
                self.mark_empty_stmt(x.body, d);
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = self.sema.ast.stmts.return_value(s) {
                    self.mark_empty_expr(e, d);
                }
            }
            StmtKind::IndirectGotoStmt => {
                let e = self.sema.ast.stmts.indirect_goto_target(s);
                self.mark_empty_expr(e, d);
            }
            StmtKind::ContractAssertStmt => {
                if let Some(v) = self.sema.ast.stmts.contract_result_name(s) {
                    self.mark_empty_local_decl(v, d);
                }
                let e = self.sema.ast.stmts.contract_cond(s);
                self.mark_empty_expr(e, d);
            }
            StmtKind::CoreturnStmt => {
                if let Some(e) = self.sema.ast.stmts.coreturn_operand(s) {
                    self.mark_empty_expr(e, d);
                }
                if let Some(e) = self.sema.ast.stmts.coreturn_promise_call(s) {
                    self.mark_empty_expr(e, d);
                }
            }
            StmtKind::CoroutineBodyStmt => {
                let b = self.sema.ast.stmts.coroutine_body(s).body;
                self.mark_empty_stmt(b, d);
            }
            StmtKind::GCCAsmStmt => {
                let es: Vec<ExprId> =
                    self.sema.ast.stmts.asm_operands(s).iter().map(|op| op.expr).collect();
                for e in es {
                    self.mark_empty_expr(e, d);
                }
            }
            StmtKind::CXXTryStmt => {
                let b = self.sema.ast.stmts.try_block(s);
                let hs: Vec<StmtId> = self
                    .sema
                    .ast
                    .lists
                    .iter::<StmtId>(self.sema.ast.stmts.try_handlers(s))
                    .collect();
                self.mark_empty_stmt(b, d);
                for h in hs {
                    self.mark_empty_stmt(h, d);
                }
            }
            StmtKind::CXXCatchStmt => {
                if let Some(v) = self.sema.ast.stmts.catch_var(s) {
                    self.mark_empty_local_decl(v, d);
                }
                let b = self.sema.ast.stmts.catch_block(s);
                self.mark_empty_stmt(b, d);
            }
        }
    }
}
