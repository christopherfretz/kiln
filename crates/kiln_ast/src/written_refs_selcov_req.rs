//! Query-time classification of written-reference entries that lie inside a
//! `requires`-expression (spec/ast.md §18.18, WP-5252).
//!
//! Nothing is recorded on `WrittenRef` for this check: when the translation
//! unit contains no `requires`-expressions this returns an empty bitmap in
//! O(1). Otherwise it combines:
//! 1. Exact lexical source ranges `[requires, }]` of every unique written
//!    `RequiresExpr` (supporting file ranges, single-macro-expansion ranges,
//!    and split-macro ranges), which distinguishes interned types and template
//!    names written inside vs outside a `requires`-expression even inside the
//!    same macro body.
//! 2. A strictly syntactic AST walk over those written `RequiresExpr` subtrees
//!    for `ExprId`/`DeclId` pattern nodes (never jumping through external
//!    default arguments, typedef/alias underlyings, or interned expression
//!    profiles).
//! 3. Enclosing `RequiresExprBody` chains and dependent `qualifier` chains.

use kiln_source::fx::FxHashSet;
use kiln_source::{FileId, Loc, SourceManager};

use super::{PatternNode, QualLink, REF_DEPENDENT, WrittenRefId, WrittenRefs};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind};
use crate::expr::{ExprFlags, ExprKind, GenericControl, OffsetofComponent};
use crate::ids::{
    ArgListId, AttrId, DeclId, ExprId, ListId, NnsId, QualType, RawId, StmtId, TemplateNameId,
    TemplateParamListId, TypeId,
};
use crate::reflect::Reflectee;
use crate::stmt::StmtKind;
use crate::templates::{Requirement, RequiresData};
use crate::types::{
    ArgView, ExcSpec, ExprOperand, FuncProto, Nns, TemplateName, TypeOfOperand, TypeView,
};

/// Source ranges `[requires, }]` of all written `RequiresExpr` nodes.
#[derive(Default)]
struct RequiresSpans {
    /// Merged sorted non-overlapping file spans `(file, lo, hi)`.
    files: Vec<(FileId, u32, u32)>,
    /// Sorted single-macro-expansion spans `(base, lo_raw, hi_raw)`.
    macros: Vec<(Loc, u32, u32)>,
    /// Split-macro spans where `requires` and `}` come from different macro
    /// expansion entries (or one file, one macro).
    splits: Vec<SplitSpan>,
}

#[derive(Clone, Copy)]
struct SplitSpan {
    lo_base: Option<Loc>,
    lo_raw: u32,
    hi_base: Option<Loc>,
    hi_raw: u32,
    file: FileId,
    file_lo: u32,
    file_hi: u32,
}

impl RequiresSpans {
    fn push(&mut self, sm: &SourceManager, req_lo: Loc, req_hi: Loc) {
        if !req_lo.is_valid() || !req_hi.is_valid() {
            return;
        }
        if !req_lo.is_macro() && !req_hi.is_macro() {
            if let (Some((f1, o1)), Some((f2, o2))) = (sm.offset_of(req_lo), sm.offset_of(req_hi))
                && f1 == f2
                && o1 <= o2
            {
                self.files.push((f1, o1, o2));
            }
            return;
        }
        if req_lo.is_macro()
            && req_hi.is_macro()
            && let (Some(e1), Some(e2)) = (sm.expansion_info(req_lo), sm.expansion_info(req_hi))
            && e1.base == e2.base
            && req_lo.to_raw() <= req_hi.to_raw()
        {
            self.macros.push((e1.base, req_lo.to_raw(), req_hi.to_raw()));
            return;
        }
        if let (Some((f1, o1)), Some((f2, o2))) =
            (sm.offset_of(sm.expansion_loc(req_lo)), sm.offset_of(sm.expansion_loc(req_hi)))
            && f1 == f2
            && o1 <= o2
        {
            let lo_base =
                req_lo.is_macro().then(|| sm.expansion_info(req_lo).map(|e| e.base)).flatten();
            let hi_base =
                req_hi.is_macro().then(|| sm.expansion_info(req_hi).map(|e| e.base)).flatten();
            self.splits.push(SplitSpan {
                lo_base,
                lo_raw: req_lo.to_raw(),
                hi_base,
                hi_raw: req_hi.to_raw(),
                file: f1,
                file_lo: o1,
                file_hi: o2,
            });
        }
    }

    fn finish(&mut self) {
        self.files.sort_unstable();
        let mut merged: Vec<(FileId, u32, u32)> = Vec::with_capacity(self.files.len());
        for &(f, lo, hi) in &self.files {
            if let Some(last) = merged.last_mut()
                && last.0 == f
                && lo <= last.2
            {
                last.2 = last.2.max(hi);
            } else {
                merged.push((f, lo, hi));
            }
        }
        self.files = merged;
        self.macros.sort_unstable_by_key(|&(base, lo, hi)| (base.to_raw(), lo, hi));
        self.macros.dedup();
    }

    fn contains(&self, sm: &SourceManager, loc: Loc) -> bool {
        if !loc.is_valid() {
            return false;
        }
        if !self.macros.is_empty() && loc.is_macro() {
            let mut cur = loc;
            for _ in 0..64 {
                if !cur.is_macro() {
                    break;
                }
                let Some(info) = sm.expansion_info(cur) else {
                    break;
                };
                let base_raw = info.base.to_raw();
                let start = self.macros.partition_point(|&(b, _, _)| b.to_raw() < base_raw);
                let cur_raw = cur.to_raw();
                for &(b, lo, hi) in &self.macros[start..] {
                    if b.to_raw() != base_raw {
                        break;
                    }
                    if lo <= cur_raw && cur_raw <= hi {
                        return true;
                    }
                }
                cur = info.expansion.lo;
            }
        }
        if !self.files.is_empty()
            && let Some((file, off)) = sm.offset_of(sm.expansion_loc(loc))
        {
            let pos = self.files.partition_point(|&(f, lo, _)| (f, lo) <= (file, off));
            if pos > 0 {
                let (f, _, hi) = self.files[pos - 1];
                if f == file && off <= hi {
                    return true;
                }
            }
        }
        if !self.splits.is_empty()
            && let Some((file, off)) = sm.offset_of(sm.expansion_loc(loc))
        {
            for &sp in &self.splits {
                if sp.file != file || off < sp.file_lo || off > sp.file_hi {
                    continue;
                }
                if sp.lo_base.is_none() && sp.hi_base.is_none() {
                    return true;
                }
                let mut cur = loc;
                let mut excluded = false;
                for _ in 0..64 {
                    if !cur.is_macro() {
                        break;
                    }
                    let Some(info) = sm.expansion_info(cur) else {
                        break;
                    };
                    if sp.lo_base == Some(info.base) && cur.to_raw() < sp.lo_raw {
                        excluded = true;
                        break;
                    }
                    if sp.hi_base == Some(info.base) && cur.to_raw() > sp.hi_raw {
                        excluded = true;
                        break;
                    }
                    cur = info.expansion.lo;
                }
                if !excluded {
                    return true;
                }
            }
        }
        false
    }
}

/// Strictly syntactic AST walker for nodes owned by written `RequiresExpr`s.
///
/// Only traverses syntactic children of expressions, statements, types, and
/// declarations lexically inside a `requires`-expression; never jumps to
/// external default arguments, typedef/alias underlyings, or interned
/// expression profiles that could belong to code outside the expression.
struct ReqWalk<'a> {
    ast: &'a Ast,
    exprs: FxHashSet<ExprId>,
    decls: FxHashSet<DeclId>,
    stmts: FxHashSet<StmtId>,
    types: FxHashSet<TypeId>,
    expr_stack: Vec<ExprId>,
    decl_stack: Vec<DeclId>,
    stmt_stack: Vec<StmtId>,
    type_stack: Vec<TypeId>,
    kids: Vec<ExprId>,
}

impl<'a> ReqWalk<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self {
            ast,
            exprs: FxHashSet::default(),
            decls: FxHashSet::default(),
            stmts: FxHashSet::default(),
            types: FxHashSet::default(),
            expr_stack: Vec::new(),
            decl_stack: Vec::new(),
            stmt_stack: Vec::new(),
            type_stack: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn push_expr(&mut self, e: ExprId) {
        if self.exprs.insert(e) {
            self.expr_stack.push(e);
        }
    }

    fn push_decl(&mut self, d: DeclId) {
        if self.decls.insert(d) {
            self.decl_stack.push(d);
        }
    }

    fn push_stmt(&mut self, s: StmtId) {
        if self.stmts.insert(s) {
            self.stmt_stack.push(s);
        }
    }

    fn push_type(&mut self, t: TypeId) {
        if self.types.insert(t) {
            self.type_stack.push(t);
        }
    }

    fn push_qual(&mut self, q: QualType) {
        self.push_type(q.ty());
    }

    fn walk_requires(&mut self, rd: RequiresData) {
        self.push_decl(rd.body);
        for p in self.ast.lists.iter::<DeclId>(rd.params) {
            self.push_decl(p);
        }
        for &req in self.ast.templates.requirements(&rd) {
            match req {
                Requirement::Simple(x) | Requirement::Nested(x) => self.push_expr(x),
                Requirement::Type(t, _) => self.push_qual(t),
                Requirement::Compound { expr, constraint, .. } => {
                    self.push_expr(expr);
                    if let Some(c) = constraint {
                        self.push_expr(c);
                    }
                }
            }
        }
    }

    fn drain(&mut self) {
        while !self.expr_stack.is_empty()
            || !self.decl_stack.is_empty()
            || !self.stmt_stack.is_empty()
            || !self.type_stack.is_empty()
        {
            while let Some(e) = self.expr_stack.pop() {
                self.visit_expr(e);
            }
            while let Some(s) = self.stmt_stack.pop() {
                self.visit_stmt(s);
            }
            while let Some(d) = self.decl_stack.pop() {
                self.visit_decl(d);
            }
            while let Some(t) = self.type_stack.pop() {
                self.visit_type(t);
            }
        }
    }

    fn walk_nns(&mut self, mut n: NnsId) {
        for _ in 0..256 {
            match self.ast.types.nns_view(n) {
                Nns::Global => break,
                Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Identifier { prefix, .. } => {
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Type { prefix, ty, .. } => {
                    self.push_qual(ty);
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Splice(e) => {
                    self.push_expr(e);
                    break;
                }
            }
        }
    }

    fn walk_template_name(&mut self, mut tn: TemplateNameId) {
        for _ in 0..16 {
            match self.ast.types.template_name_view(tn) {
                TemplateName::Qualified { nns, underlying, .. } => {
                    self.walk_nns(nns);
                    tn = underlying;
                }
                TemplateName::DependentIdentifier { nns, .. } => {
                    self.walk_nns(nns);
                    break;
                }
                _ => break,
            }
        }
    }

    fn walk_args(&mut self, args: ArgListId) {
        let mut stack = vec![args];
        while let Some(l) = stack.pop() {
            for &a in self.ast.types.args(l) {
                match a.view() {
                    ArgView::Type(t) => self.push_qual(t),
                    ArgView::Expr { expr, .. } => self.push_expr(expr),
                    ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                        self.walk_template_name(tn);
                    }
                    ArgView::Pack(inner) => stack.push(inner),
                    ArgView::Profile(_) | ArgView::Value { .. } | ArgView::Null => {}
                }
            }
        }
    }

    fn walk_func_proto(&mut self, p: &FuncProto) {
        self.push_qual(p.ret());
        for &param in self.ast.types.params(p) {
            self.push_qual(param);
        }
        match self.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr, .. } => self.push_expr(expr),
            ExcSpec::Dynamic(tl) => {
                for &t in self.ast.types.type_list_types(tl) {
                    self.push_qual(t);
                }
            }
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::DependentNoexcept(_)
            | ExcSpec::Deferred(_) => {}
        }
    }

    fn walk_template_param_list(&mut self, list: TemplateParamListId, depth: u32) {
        if depth > 64 {
            return;
        }
        let pl = self.ast.templates.param_list(list);
        if let Some(r) = pl.requires {
            self.push_expr(r);
        }
        for p in self.ast.lists.iter::<DeclId>(pl.params) {
            self.push_decl(p);
            if let Some(parm) = self.ast.template_parm(p)
                && let Some(inner) = parm.params
            {
                self.walk_template_param_list(inner, depth + 1);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per syntactic expression kind")]
    fn visit_expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let n = *ast.exprs.get(e);
        self.kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut self.kids);
        for i in 0..self.kids.len() {
            let k = self.kids[i];
            self.push_expr(k);
        }
        match n.kind() {
            ExprKind::PackIndexingExpr => {
                if let Some(a) = ExprId::from_raw(n.a()) {
                    self.push_expr(a);
                }
                if let Some(b) = ExprId::from_raw(n.b()) {
                    self.push_expr(b);
                }
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(src) = ast.exprs.opaque_source(e) {
                    self.push_expr(src);
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, written) = ast.exprs.rewritten_written(e);
                for w in ast.lists.iter::<ExprId>(written) {
                    self.push_expr(w);
                }
            }
            ExprKind::CoawaitExpr | ExprKind::CoyieldExpr => {
                for item in ast.lists.iter::<ExprId>(ListId::new(n.a())) {
                    self.push_expr(item);
                }
            }
            ExprKind::StmtExpr => {
                self.push_stmt(ast.exprs.stmt_expr_body(e));
            }
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                self.push_decl(l.closure);
                if let Some(op) = l.call_op {
                    self.push_decl(op);
                    if let Some(t) = ast.described_template(op) {
                        self.push_decl(t);
                    }
                }
                for cap in &l.captures {
                    if cap.init
                        && let Some(v) = cap.var
                    {
                        self.push_decl(v);
                    }
                }
                if let Some(inits) = l.inits {
                    for init in ast.lists.iter::<ExprId>(inits) {
                        self.push_expr(init);
                    }
                }
                if let Some(b) = l.body {
                    self.push_stmt(b);
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(&rd) = ast.requires_of(e) {
                    self.walk_requires(rd);
                }
            }
            ExprKind::InitListExpr => {
                if let Some(syn) = ast.exprs.syntactic_list(e) {
                    self.push_expr(syn);
                }
            }
            ExprKind::CXXNewExpr => {
                self.push_qual(ast.exprs.new_extra(e).allocated_ty);
            }
            ExprKind::CXXTypeidExpr | ExprKind::UnaryExprOrTypeTraitExpr
                if n.has(ExprFlags::ARG_IS_TYPE) =>
            {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.push_qual(q);
                }
            }
            ExprKind::VAArgExpr | ExprKind::CXXPseudoDestructorExpr => {
                if let Some(q) = QualType::from_raw(n.b()) {
                    self.push_qual(q);
                }
            }
            ExprKind::TypeTraitExpr => {
                for &raw in ast.lists.get(ListId::new(n.a())) {
                    if let Some(q) = QualType::from_raw(raw) {
                        self.push_qual(q);
                    }
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.push_qual(q);
                }
                if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                    && let Some(dim) = extra.dim
                {
                    self.push_expr(dim);
                }
            }
            ExprKind::CXXReflectExpr if n.aux() != Reflectee::DEPENDENT_NAME_TAG => {
                if let Reflectee::Type(t) = ast.reflect_operand(e) {
                    self.push_qual(t);
                }
            }
            ExprKind::GenericSelectionExpr => {
                if let GenericControl::Type(t, _) = ast.exprs.generic_control(e, &ast.lists) {
                    self.push_qual(t);
                }
                for assoc in ast.exprs.generic_assocs(e, &ast.lists) {
                    if let Some(t) = assoc.ty {
                        self.push_qual(t);
                    }
                    self.push_expr(assoc.expr);
                }
            }
            ExprKind::ConceptSpecializationExpr | ExprKind::SubstNonTypeTemplateParmPackExpr => {
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.walk_args(args);
                }
            }
            ExprKind::DeclRefExpr => {
                if let Some(x) = ast.exprs.decl_ref_extra(e) {
                    if let Some(q) = x.qualifier {
                        self.walk_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.walk_args(args);
                    }
                }
            }
            ExprKind::MemberExpr => {
                if let Some(x) = ast.exprs.cold.member_extra.get(e) {
                    if let Some(q) = x.qualifier {
                        self.walk_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.walk_args(args);
                    }
                }
                if let Some(x) = ast.exprs.cold.member_overload.get(e) {
                    if let Some(q) = x.qualifier {
                        self.walk_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.walk_args(args);
                    }
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.walk_nns(q);
                }
            }
            ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CompoundLiteralExpr => {
                self.push_qual(n.ty());
            }
            k if k.is_cast() && k != ExprKind::ImplicitCastExpr => {
                self.push_qual(ast.exprs.cast_written_type(e).unwrap_or(n.ty()));
            }
            _ => {}
        }
        if let Some(&t) = ast.exprs.cold.cast_written.get(e) {
            self.push_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.compound_literal_written.get(e) {
            self.push_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.dtor_written_type.get(e) {
            self.push_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.conv_written_type.get(e) {
            self.push_qual(t);
        }
        if let Some((t, comps)) = ast.exprs.offsetof_pattern(e) {
            self.push_qual(t);
            for comp in comps {
                if let OffsetofComponent::Index { index, .. } = *comp {
                    self.push_expr(index);
                }
            }
        }
        if let Some((t, _)) = ast.exprs.cold.offsetof_designator.get(e) {
            self.push_qual(*t);
        }
        if let Some(&args) = ast.exprs.cold.splice_args.get(e) {
            self.walk_args(args);
        }
        if let Some(&args) = ast.templates.expr_targs.get(e) {
            self.walk_args(args);
        }
        if let Some(&q) = ast.templates.expr_nns.get(e) {
            self.walk_nns(q);
        }
        if let Some(&args) = ast.templates.size_of_pack_partial.get(e) {
            self.walk_args(args);
        }
        if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
            self.push_expr(orig);
        }
        if let Some(&w) = ast.templates.pack_index_written.get(e) {
            self.push_expr(w);
        }
        if let Some(&(t, _)) = ast.templates.pseudo_dtor_first.get(e) {
            self.push_qual(t);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per statement kind")]
    fn visit_stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let stmts = &ast.stmts;
        let lists = &ast.lists;
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                    self.push_stmt(c);
                }
            }
            StmtKind::DeclStmt => {
                for d in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    self.push_decl(d);
                }
            }
            StmtKind::ExprStmt => self.push_expr(stmts.expr_stmt_expr(s)),
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                if let Some(st) = i.init {
                    self.push_stmt(st);
                }
                if let Some(e) = i.cond {
                    self.push_expr(e);
                }
                if let Some(st) = i.then {
                    self.push_stmt(st);
                }
                if let Some(st) = i.els {
                    self.push_stmt(st);
                }
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                if let Some(st) = w.init {
                    self.push_stmt(st);
                }
                self.push_expr(w.cond);
                self.push_stmt(w.body);
            }
            StmtKind::CaseStmt => {
                let c = *stmts.case_data(s);
                self.push_expr(c.lhs);
                if let Some(e) = c.rhs {
                    self.push_expr(e);
                }
                self.push_stmt(c.sub);
            }
            StmtKind::DefaultStmt => self.push_stmt(stmts.default_sub(s)),
            StmtKind::LabelStmt => self.push_stmt(stmts.sub_stmt(s)),
            StmtKind::AttributedStmt => {
                let mut exprs = Vec::new();
                for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                    ast.attr_written_exprs(a, &mut exprs);
                }
                for e in exprs {
                    self.push_expr(e);
                }
                self.push_stmt(stmts.sub_stmt(s));
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *stmts.loop_data(s);
                if let Some(st) = l.init {
                    self.push_stmt(st);
                }
                if let Some(e) = l.cond {
                    self.push_expr(e);
                }
                if let Some(e) = l.inc {
                    self.push_expr(e);
                }
                if let Some(st) = l.body {
                    self.push_stmt(st);
                }
            }
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                if let Some(st) = r.init {
                    self.push_stmt(st);
                }
                if let Some(e) = r.cond {
                    self.push_expr(e);
                }
                if let Some(e) = r.inc {
                    self.push_expr(e);
                }
                self.push_stmt(r.body);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *stmts.expansion_data(s);
                if let Some(st) = x.init {
                    self.push_stmt(st);
                }
                for e in lists.iter::<ExprId>(x.exprs) {
                    self.push_expr(e);
                }
                if let Some(e) = x.range_init {
                    self.push_expr(e);
                }
                self.push_stmt(x.body);
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = stmts.return_value(s) {
                    self.push_expr(e);
                }
            }
            StmtKind::IndirectGotoStmt => self.push_expr(stmts.indirect_goto_target(s)),
            StmtKind::ContractAssertStmt => self.push_expr(stmts.contract_cond(s)),
            StmtKind::CoreturnStmt => {
                if let Some(e) = stmts.coreturn_operand(s) {
                    self.push_expr(e);
                }
            }
            StmtKind::CoroutineBodyStmt => {
                self.push_stmt(stmts.coroutine_body(s).body);
            }
            StmtKind::GCCAsmStmt => {
                for op in stmts.asm_operands(s) {
                    self.push_expr(op.expr);
                }
            }
            StmtKind::CXXTryStmt => {
                self.push_stmt(stmts.try_block(s));
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    self.push_stmt(h);
                }
            }
            StmtKind::CXXCatchStmt => {
                if let Some(v) = stmts.catch_var(s) {
                    self.push_decl(v);
                }
                self.push_stmt(stmts.catch_block(s));
            }
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "visits every syntactic declaration child")]
    fn visit_decl(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if let Some(t) = ast.decls.written_decl_type(d).or_else(|| n.ty()) {
            self.push_qual(t);
        }
        if let Some(&q) = ast.decls.cold.decl_qualifier.get(d) {
            self.walk_nns(q);
        }
        if let Some(&e) = ast.decls.cold.explicit_expr.get(d) {
            self.push_expr(e);
        }
        if let Some(&e) = ast.decls.cold.alignment.get(d) {
            self.push_expr(e);
        }
        if let Some(&e) = ast.decls.cold.binding_expr.get(d) {
            self.push_expr(e);
        }
        if let Some(&cs) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(cs) {
                self.push_stmt(s);
            }
        }
        if let Some(&req) = ast.templates.trailing_requires.get(d) {
            self.push_expr(req);
        }
        if n.has(DeclFlags::HAS_ATTRS) {
            let mut exprs = Vec::new();
            for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
                ast.attr_written_exprs(a, &mut exprs);
            }
            for e in exprs {
                self.push_expr(e);
            }
        }
        for ann in ast.lists.iter::<crate::annot::AnnId>(ast.annots.of_decl(d)) {
            self.push_expr(ast.annots.get(ann).expr);
        }
        for ci in ast.ctor_inits(d) {
            self.push_expr(ci.init);
        }
        if let Some(f) = ast.decls.function(d) {
            for p in ast.lists.iter::<DeclId>(f.params) {
                self.push_decl(p);
            }
            if let Some(b) = f.body {
                self.push_stmt(b);
            }
        }
        if let Some(v) = ast.decls.var(d)
            && let Some(init) = v.init
        {
            self.push_expr(init);
        }
        if let Some(p) = ast.decls.param(d) {
            if let Some(def) = p.default_arg {
                self.push_expr(def);
            }
            if let Some(t) = p.original_ty {
                self.push_qual(t);
            }
        }
        if let Some(f) = ast.decls.field(d) {
            if let Some(bw) = f.bit_width {
                self.push_expr(bw);
            }
            if let Some(init) = f.init {
                self.push_expr(init);
            }
        }
        if let Some(e) = ast.decls.enumerator(d)
            && let Some(init) = e.init
        {
            self.push_expr(init);
        }
        if let Some(en) = ast.decls.enumeration(d)
            && let Some(t) = en.int_type
        {
            self.push_qual(t);
        }
        if let Some(sa) = ast.decls.static_assert(d) {
            self.push_expr(sa.cond);
            if let Some(m) = sa.message {
                self.push_expr(m);
            }
        }
        if let Some(td) = ast.decls.typedef(d) {
            self.push_qual(td.underlying);
        }
        if ast.decls.record(d).is_some() {
            for b in ast.decls.bases(d, &ast.lists) {
                self.push_qual(b.ty);
            }
            for m in ast.decls.members(d) {
                self.push_decl(m);
            }
        }
        if let Some(info) = ast.template_info(d) {
            self.walk_template_param_list(info.params, 0);
            if let Some(p) = info.pattern {
                self.push_decl(p);
            }
            if let Some(c) = info.constraint {
                self.push_expr(c);
            }
        }
        if let Some(parm) = ast.template_parm(d)
            && let Some(c) = parm.constraint
        {
            self.push_expr(c);
        }
    }

    fn visit_type(&mut self, t: TypeId) {
        let types = &self.ast.types;
        match types.view(t) {
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. } => self.push_qual(x),
            TypeView::BitInt { width_expr: Some(e), .. }
            | TypeView::DependentBitInt { width: ExprOperand::Expr(e), .. }
            | TypeView::Decltype { expr: e, .. }
            | TypeView::Splice { operand: ExprOperand::Expr(e), .. } => self.push_expr(e),
            TypeView::Vector { elem, size_expr, .. } => {
                self.push_qual(elem);
                if let Some(e) = size_expr {
                    self.push_expr(e);
                }
            }
            TypeView::QualifiedArray { base, .. } => self.push_type(base),
            TypeView::MemberPointer { pointee, class } => {
                self.push_qual(pointee);
                self.push_type(class);
            }
            TypeView::ConstantArray(a) => {
                self.push_qual(a.elem);
                if let Some(e) = a.size_expr {
                    self.push_expr(e);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.push_qual(elem);
                self.push_expr(size);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.push_qual(elem);
                if let ExprOperand::Expr(e) = size {
                    self.push_expr(e);
                }
            }
            TypeView::Function(p) => self.walk_func_proto(&p),
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.walk_nns(n);
                }
                self.push_qual(named);
            }
            TypeView::DependentName { nns, .. } => self.walk_nns(nns),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.walk_nns(nns);
                self.walk_args(args);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.walk_template_name(name);
                self.walk_args(args);
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.push_qual(pattern);
                if let ExprOperand::Expr(e) = index {
                    self.push_expr(e);
                }
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.push_expr(e),
                TypeOfOperand::Type(ty) => self.push_qual(ty),
                TypeOfOperand::Profile(_) => {}
            },
            TypeView::Auto { args: Some(a), .. } => self.walk_args(a),
            _ => {}
        }
    }
}

/// Whether `d` or any enclosing lexical context up to 16 steps is a
/// `DeclKind::RequiresExprBody`.
fn enclosed_in_requires_body(ast: &Ast, mut d: DeclId) -> bool {
    for _ in 0..16 {
        if ast.decls.get(d).kind() == DeclKind::RequiresExprBody {
            return true;
        }
        let Some(next) = ast.decls.get(d).ctx() else {
            break;
        };
        if next == d {
            break;
        }
        d = next;
    }
    false
}

/// Per-entry bitmap: whether dependent entry `id` lies inside a
/// `requires`-expression. Returns an empty vector when the AST contains no
/// `requires`-expressions.
pub(super) fn classify_requires_entries(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
) -> Vec<bool> {
    if ast.templates.requires_len() == 0 || refs.is_empty() {
        return Vec::new();
    }
    let mut seen_bodies: FxHashSet<DeclId> = FxHashSet::default();
    let mut spans = RequiresSpans::default();
    let mut walk = ReqWalk::new(ast);
    let mut any = false;
    for raw in 1..=ast.exprs.len() {
        let e = ExprId::new(raw as u32);
        if ast.exprs.get(e).kind() != ExprKind::RequiresExpr {
            continue;
        }
        let Some(&rd) = ast.requires_of(e) else { continue };
        if !seen_bodies.insert(rd.body) {
            continue;
        }
        any = true;
        spans.push(sm, ast.begin_loc(e), ast.end_loc(e));
        walk.walk_requires(rd);
    }
    if !any {
        return Vec::new();
    }
    spans.finish();
    walk.drain();

    let mut in_requires = vec![false; refs.len()];
    for (id, entry) in refs.iter() {
        if entry.flags & REF_DEPENDENT == 0 {
            continue;
        }
        if spans.contains(sm, entry.range.lo)
            || entry.enclosing.is_some_and(|enc| enclosed_in_requires_body(ast, enc))
        {
            in_requires[id.index()] = true;
        }
    }
    for (node, id) in refs.pattern_nodes() {
        let idx = id.index();
        if idx >= in_requires.len() || in_requires[idx] || refs.get(id).flags & REF_DEPENDENT == 0 {
            continue;
        }
        let hit = match node {
            PatternNode::Expr(e)
            | PatternNode::Oper(e, _)
            | PatternNode::ExprType(e)
            | PatternNode::ExprRow(e) => walk.exprs.contains(&e),
            PatternNode::Decl(d)
            | PatternNode::DeclType(d)
            | PatternNode::Base(d, _)
            | PatternNode::MemInit(d, _) => walk.decls.contains(&d),
            PatternNode::Type(_, loc) | PatternNode::Template(_, loc) => spans.contains(sm, loc),
        };
        if hit {
            in_requires[idx] = true;
        }
    }
    // Propagate along dependent qualifier chains so every NNS entry of a
    // marked name is also marked even if its own location fell outside.
    for i in 0..in_requires.len() {
        if !in_requires[i] {
            continue;
        }
        let mut cur = WrittenRefId::from_index(i);
        while let QualLink::Entry(q) = refs.get(cur).qualifier.link() {
            let qi = q.index();
            if qi >= in_requires.len() || in_requires[qi] {
                break;
            }
            if refs.get(q).flags & REF_DEPENDENT != 0 {
                in_requires[qi] = true;
            }
            cur = q;
        }
    }
    in_requires
}

/// Count probe (not for merging): the uses of alias templates written in
/// function declaration `d`'s return and parameter types, of which an
/// argument is instantiation-dependent and not dependent. `(alias use, all
/// other arguments are free of template parameters)`.
pub fn shape_alias_uses(ast: &Ast, d: DeclId) -> Vec<(TypeId, bool)> {
    let mut w = ReqWalk::new(ast);
    if let Some(t) = ast.decls.written_decl_type(d) {
        w.push_qual(t);
    }
    if let Some(t) = ast.decls.get(d).ty() {
        w.push_qual(t);
    }
    if let Some(f) = ast.decls.function(d) {
        for p in ast.lists.iter::<DeclId>(f.params) {
            if let Some(t) = ast.decls.written_decl_type(p).or_else(|| ast.decls.get(p).ty()) {
                w.push_qual(t);
            }
            if let Some(t) = ast.decls.param(p).and_then(|x| x.original_ty) {
                w.push_qual(t);
            }
        }
    }
    w.drain();
    let mut out: Vec<(TypeId, bool)> = w
        .types
        .iter()
        .filter_map(|&t| match ast.types.view(t) {
            TypeView::TemplateSpecialization { args, alias: true, .. }
                if shape_arg_list(ast, args) =>
            {
                let dep = crate::types::TypeFlags::DEPENDENT;
                Some((t, !ast.types.arg_list_flags(args).contains(dep)))
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|x| x.0.raw());
    out
}

/// Whether an argument of `args` is instantiation-dependent, not dependent.
pub fn shape_arg_list(ast: &Ast, args: ArgListId) -> bool {
    use crate::types::TypeFlags;
    ast.types.args(args).iter().any(|&a| match a.view() {
        ArgView::Pack(l) => shape_arg_list(ast, l),
        _ => {
            let f = ast.types.arg_flags(a);
            f.contains(TypeFlags::INSTANTIATION_DEPENDENT)
                && !f.intersects(TypeFlags::DEPENDENT | TypeFlags::UNEXPANDED_PACK)
        }
    })
}
