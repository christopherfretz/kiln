//! Expression reachability over an [`Ast`] (spec/ast.md §5.1): walks every
//! root in the AST (declarations, statements, attributes, annotations, types,
//! template tables, constant values, and cold/side maps) and marks every
//! reachable [`ExprId`].

use crate::ast::Ast;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::{CtorInitKind, FriendTarget, VarEvalState};
use crate::expr::{ExprFlags, ExprKind, GenericControl, OffsetofComponent, OffsetofStep};
use crate::ids::{
    AnnId, ArgListId, AttrId, ConstValueId, DeclId, ExprId, ListId, NnsId, QualType, RawId,
    ReflectionId, StmtId, TemplateParamListId, TypeId,
};
use crate::reflect::Reflectee;
use crate::roles::{Role, Words, attr_roles};
use crate::stmt::StmtKind;
use crate::templates::{PatternMemInitArgs, PatternMemInitId, Requirement};
use crate::types::{
    ArgView, ExcSpec, ExprOperand, FuncProto, Nns, NoexceptValue, TemplateArg, TypeOfOperand,
    TypeView,
};

/// One reachable expression node classified for reach accounting
/// (spec/ast.md §5.1, §23.4.2; WP-5216).
///
/// The three states are:
/// - `is_copy == false, copy_origin == None`: written original (or shared node);
/// - `is_copy == true, copy_origin == Some(orig)`: copy of root original `orig`
///   in a pattern friend;
/// - `is_copy == true, copy_origin == None`: synthesized friend-instantiation
///   copy with no written pattern expression (e.g. default-initialization of a
///   local variable, condition-variable conversion, or dependent range-for
///   desugaring).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReachableExpr {
    /// The reachable expression id.
    pub expr: ExprId,
    /// True when `expr` was created during friend instantiation
    /// ([`Ast::is_friend_copy`]).
    pub is_copy: bool,
    /// When `is_copy` is true and a written pattern expression exists, the
    /// root original expression in the pattern friend; `None` for a written
    /// original or a synthesized friend copy without a pattern expression.
    pub copy_origin: Option<ExprId>,
}

/// Reusable decl-scoped reachability walker with optional id floors for
/// expressions, statements, types, and constants, and `O(touched)` reset per
/// root (spec/ast.md §5.1; WP-5216). Declarations are never pruned by id.
pub struct DeclReachWalker<'a> {
    reach: Reach<'a>,
}

impl std::fmt::Debug for DeclReachWalker<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclReachWalker")
            .field("expr_floor", &self.reach.expr_floor)
            .field("stmt_floor", &self.reach.stmt_floor)
            .field("type_floor", &self.reach.type_floor)
            .field("const_floor", &self.reach.const_floor)
            .finish()
    }
}

impl<'a> DeclReachWalker<'a> {
    /// Creates a reusable decl-scoped walker skipping expression, statement,
    /// type, and constant ids at or below the given watermarks (`0` disables
    /// pruning for that arena). Declarations are never pruned by id.
    #[must_use]
    pub fn new(
        ast: &'a Ast,
        expr_floor: usize,
        stmt_floor: usize,
        type_floor: usize,
        const_floor: usize,
    ) -> Self {
        Self { reach: Reach::with_floors(ast, expr_floor, stmt_floor, type_floor, const_floor) }
    }

    /// Walks `decl` (decl-scoped, without cross-declaration edges) and returns
    /// every reached [`ExprId`] above `expr_floor` in deterministic walk order,
    /// resetting visited bitmaps in `O(touched)` time.
    ///
    /// When `subst_nttp_watermark` is `Some(wm)`, a `SubstNonTypeTemplateParmExpr`
    /// replacement child is followed iff `k.index() as usize > wm`; when `None`,
    /// it is followed iff `ast.is_friend_copy(k)`.
    pub fn walk(&mut self, decl: DeclId, subst_nttp_watermark: Option<usize>) -> Vec<ExprId> {
        self.reach.subst_nttp_watermark = subst_nttp_watermark;
        self.reach.seed_decl(decl, true);
        self.reach.drain();
        let out = std::mem::take(&mut self.reach.reached_exprs);
        self.reach.reset_touched();
        out
    }
}

struct Reach<'a> {
    ast: &'a Ast,
    follow_cross_decl: bool,
    expr_floor: usize,
    stmt_floor: usize,
    type_floor: usize,
    const_floor: usize,
    subst_nttp_watermark: Option<usize>,
    track_touched: bool,
    exprs: Vec<bool>,
    stmts: Vec<bool>,
    types: Vec<bool>,
    consts: Vec<bool>,
    decls: Vec<bool>,
    touched_exprs: Vec<usize>,
    touched_stmts: Vec<usize>,
    touched_types: Vec<usize>,
    touched_consts: Vec<usize>,
    touched_decls: Vec<usize>,
    reached_exprs: Vec<ExprId>,
    expr_stack: Vec<ExprId>,
    stmt_stack: Vec<StmtId>,
    type_stack: Vec<TypeId>,
    const_stack: Vec<ConstValueId>,
    kids: Vec<ExprId>,
}

impl<'a> Reach<'a> {
    fn new(ast: &'a Ast, follow_cross_decl: bool) -> Self {
        Reach {
            ast,
            follow_cross_decl,
            expr_floor: 0,
            stmt_floor: 0,
            type_floor: 0,
            const_floor: 0,
            subst_nttp_watermark: None,
            track_touched: false,
            exprs: vec![false; ast.exprs.len() + 1],
            stmts: vec![false; ast.stmts.len() + 1],
            types: vec![false; ast.types.len() + 1],
            consts: vec![false; ast.consts.len() + 1],
            decls: if follow_cross_decl { Vec::new() } else { vec![false; ast.decls.len() + 1] },
            touched_exprs: Vec::new(),
            touched_stmts: Vec::new(),
            touched_types: Vec::new(),
            touched_consts: Vec::new(),
            touched_decls: Vec::new(),
            reached_exprs: Vec::new(),
            expr_stack: Vec::new(),
            stmt_stack: Vec::new(),
            type_stack: Vec::new(),
            const_stack: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn with_floors(
        ast: &'a Ast,
        expr_floor: usize,
        stmt_floor: usize,
        type_floor: usize,
        const_floor: usize,
    ) -> Self {
        Reach {
            ast,
            follow_cross_decl: false,
            expr_floor,
            stmt_floor,
            type_floor,
            const_floor,
            subst_nttp_watermark: None,
            track_touched: true,
            exprs: vec![false; (ast.exprs.len() + 1).saturating_sub(expr_floor)],
            stmts: vec![false; (ast.stmts.len() + 1).saturating_sub(stmt_floor)],
            types: vec![false; (ast.types.len() + 1).saturating_sub(type_floor)],
            consts: vec![false; (ast.consts.len() + 1).saturating_sub(const_floor)],
            decls: vec![false; ast.decls.len() + 1],
            touched_exprs: Vec::new(),
            touched_stmts: Vec::new(),
            touched_types: Vec::new(),
            touched_consts: Vec::new(),
            touched_decls: Vec::new(),
            reached_exprs: Vec::new(),
            expr_stack: Vec::new(),
            stmt_stack: Vec::new(),
            type_stack: Vec::new(),
            const_stack: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn reset_touched(&mut self) {
        for idx in self.touched_exprs.drain(..) {
            self.exprs[idx] = false;
        }
        for idx in self.touched_stmts.drain(..) {
            self.stmts[idx] = false;
        }
        for idx in self.touched_types.drain(..) {
            self.types[idx] = false;
        }
        for idx in self.touched_consts.drain(..) {
            self.consts[idx] = false;
        }
        for idx in self.touched_decls.drain(..) {
            self.decls[idx] = false;
        }
        self.expr_stack.clear();
        self.stmt_stack.clear();
        self.type_stack.clear();
        self.const_stack.clear();
        self.subst_nttp_watermark = None;
    }

    fn mark_expr(&mut self, e: ExprId) {
        let idx = e.index() as usize;
        if idx <= self.expr_floor {
            return;
        }
        let slot_idx = idx - self.expr_floor;
        if let Some(slot) = self.exprs.get_mut(slot_idx)
            && !*slot
        {
            *slot = true;
            if self.track_touched {
                self.touched_exprs.push(slot_idx);
                self.reached_exprs.push(e);
            }
            self.expr_stack.push(e);
        }
    }

    fn mark_stmt(&mut self, s: StmtId) {
        let idx = s.index() as usize;
        if idx <= self.stmt_floor {
            return;
        }
        let slot_idx = idx - self.stmt_floor;
        if let Some(slot) = self.stmts.get_mut(slot_idx)
            && !*slot
        {
            *slot = true;
            if self.track_touched {
                self.touched_stmts.push(slot_idx);
            }
            self.stmt_stack.push(s);
        }
    }

    fn mark_type(&mut self, t: TypeId) {
        let idx = t.index() as usize;
        if idx <= self.type_floor {
            if !self.ast.types.exc_protos.is_empty()
                && let Some(&proto) = self.ast.types.exc_protos.get(&t)
            {
                self.mark_func_proto(&proto);
            }
            return;
        }
        let slot_idx = idx - self.type_floor;
        if let Some(slot) = self.types.get_mut(slot_idx)
            && !*slot
        {
            *slot = true;
            if self.track_touched {
                self.touched_types.push(slot_idx);
            }
            self.type_stack.push(t);
        }
    }

    fn mark_qual(&mut self, q: QualType) {
        self.mark_type(q.ty());
    }

    fn mark_const(&mut self, c: ConstValueId) {
        let idx = c.index() as usize;
        if idx <= self.const_floor {
            return;
        }
        let slot_idx = idx - self.const_floor;
        if let Some(slot) = self.consts.get_mut(slot_idx)
            && !*slot
        {
            *slot = true;
            if self.track_touched {
                self.touched_consts.push(slot_idx);
            }
            self.const_stack.push(c);
        }
    }

    fn mark_nns(&mut self, mut n: NnsId) {
        for _ in 0..512 {
            match self.ast.types.nns_view(n) {
                Nns::Global => break,
                Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Identifier { prefix, .. } => {
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Type { prefix, ty, .. } => {
                    self.mark_qual(ty);
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Splice(e) => {
                    self.mark_expr(e);
                    break;
                }
            }
        }
    }

    fn mark_arg(&mut self, a: TemplateArg) {
        match a.view() {
            ArgView::Type(t) => self.mark_qual(t),
            ArgView::Expr { expr, profile } => {
                self.mark_expr(expr);
                if self.follow_cross_decl
                    && let Some(p) = profile
                    && let Some(e) = self.ast.types.profile_expr(p)
                {
                    self.mark_expr(e);
                }
            }
            ArgView::Profile(p) => {
                if self.follow_cross_decl
                    && let Some(e) = self.ast.types.profile_expr(p)
                {
                    self.mark_expr(e);
                }
            }
            ArgView::Value { value, ty } => {
                self.mark_const(value);
                self.mark_qual(ty);
            }
            ArgView::Pack(l) => self.mark_args(l),
            ArgView::Template(_) | ArgView::TemplateExpansion { .. } | ArgView::Null => {}
        }
    }

    fn mark_args(&mut self, args: ArgListId) {
        let mut stack = vec![args];
        while let Some(l) = stack.pop() {
            for &a in self.ast.types.args(l) {
                match a.view() {
                    ArgView::Pack(inner) => stack.push(inner),
                    _ => self.mark_arg(a),
                }
            }
        }
    }

    fn mark_attr(&mut self, a: AttrId) {
        let n = *self.ast.attrs.get(a);
        let Some(roles) = attr_roles(n.kind) else {
            return;
        };
        let words = Words { flags: n.flags, aux: 0, a: n.a, b: n.b };
        self.mark_attr_word(&roles.a, words, n.a);
        self.mark_attr_word(&roles.b, words, n.b);
    }

    fn mark_attr_word(&mut self, role: &Role, words: Words, val: u32) {
        match role.resolve(words) {
            Role::Expr => {
                if let Some(e) = ExprId::from_raw(val) {
                    self.mark_expr(e);
                }
            }
            Role::Opt(inner) => {
                if val != 0 {
                    self.mark_attr_word(inner, words, val);
                }
            }
            Role::List(inner) => {
                if let Some(l) = ListId::from_raw(val) {
                    match inner.resolve(words) {
                        Role::Expr => {
                            for e in self.ast.lists.iter::<ExprId>(l) {
                                self.mark_expr(e);
                            }
                        }
                        Role::Type => {
                            for raw in self.ast.lists.get(l) {
                                if let Some(q) = QualType::from_raw(*raw) {
                                    self.mark_qual(q);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Role::Type => {
                if let Some(q) = QualType::from_raw(val) {
                    self.mark_qual(q);
                }
            }
            Role::TypeId => {
                if let Some(t) = TypeId::from_raw(val) {
                    self.mark_type(t);
                }
            }
            _ => {}
        }
    }

    fn mark_template_param_list(&mut self, list: TemplateParamListId, depth: u32) {
        if depth > 64 {
            return;
        }
        let ast = self.ast;
        let pl = ast.templates.param_list(list);
        if let Some(r) = pl.requires {
            self.mark_expr(r);
        }
        for p in ast.lists.iter::<DeclId>(pl.params) {
            if let Some(t) = ast.decls.get(p).ty() {
                self.mark_qual(t);
            }
            if let Some(parm) = ast.template_parm(p) {
                if let Some(c) = parm.constraint {
                    self.mark_expr(c);
                }
                if let Some(inner) = parm.params {
                    self.mark_template_param_list(inner, depth + 1);
                }
            }
            if let Some(&def) = ast.templates.defaults.get(p) {
                self.mark_arg(def);
            }
        }
    }

    fn mark_annot(&mut self, a: AnnId) {
        let n = *self.ast.annots.get(a);
        self.mark_expr(n.expr);
        self.mark_qual(n.written_type);
        if let Some(v) = n.value {
            self.mark_const(v);
        }
    }

    fn mark_reflectee(&mut self, r: Reflectee) {
        match r {
            Reflectee::Type(t) => self.mark_qual(t),
            Reflectee::Value(c) | Reflectee::Object(c) => self.mark_const(c),
            Reflectee::Annotation(a) => self.mark_annot(a),
            Reflectee::DataMemberSpec(dms) => {
                if let Some(d) = self.ast.reflections.dms(dms) {
                    self.mark_qual(d.ty);
                }
            }
            Reflectee::Null
            | Reflectee::Decl(_)
            | Reflectee::Namespace(_)
            | Reflectee::NamespaceAlias(_)
            | Reflectee::Template(_)
            | Reflectee::BaseSpec(_, _)
            | Reflectee::FnParam(_, _) => {}
        }
    }

    fn mark_reflection(&mut self, id: ReflectionId) {
        let r = self.ast.reflections.get(id);
        self.mark_reflectee(r);
    }

    fn mark_func_proto(&mut self, p: &FuncProto) {
        self.mark_qual(p.ret());
        for &param in self.ast.types.params(p) {
            self.mark_qual(param);
        }
        match self.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr, value } => {
                self.mark_expr(expr);
                if self.follow_cross_decl
                    && let NoexceptValue::Dependent(prof) = value
                    && let Some(e) = self.ast.types.profile_expr(prof)
                {
                    self.mark_expr(e);
                }
            }
            ExcSpec::DependentNoexcept(prof) => {
                if self.follow_cross_decl
                    && let Some(e) = self.ast.types.profile_expr(prof)
                {
                    self.mark_expr(e);
                }
            }
            ExcSpec::Dynamic(tl) => {
                for &t in self.ast.types.type_list_types(tl) {
                    self.mark_qual(t);
                }
            }
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::Deferred(_) => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "visits every declaration slot and side map")]
    fn seed_roots(&mut self) {
        let ast = self.ast;
        if let Some(e) = ast.types.vla_star_bound {
            self.mark_expr(e);
        }
        for (_, site) in ast.contract_sites.iter() {
            self.mark_const(site.file);
            self.mark_const(site.function);
            self.mark_const(site.comment);
        }
        for (id, _) in ast.written_refs.subst_keys() {
            for slot in ast.written_refs.subst_root(id) {
                if let Some(e) = slot.as_expr() {
                    self.mark_expr(e);
                } else if let Some(q) = slot.as_type() {
                    self.mark_qual(q);
                } else if let Some(a) = slot.as_args() {
                    self.mark_args(a);
                }
            }
        }
        for d in ast.decls.ids() {
            self.seed_decl(d, false);
        }
    }

    /// True when parameter `param_decl`'s `default_arg` `e` was inherited from
    /// an earlier redeclaration of its owning function rather than written on
    /// this declaration (WP-5216).
    fn is_inherited_param_default(&self, param_decl: DeclId, index: u16, e: ExprId) -> bool {
        let ast = self.ast;
        let Some(fn_decl) = ast.decls.get(param_decl).ctx() else {
            return false;
        };
        let has_same = |r: DeclId| {
            ast.decls
                .function(r)
                .and_then(|f| ast.lists.at::<DeclId>(f.params, usize::from(index)))
                .and_then(|rp| ast.decls.param(rp))
                .is_some_and(|pd| pd.default_arg == Some(e))
        };
        if ast.is_pattern_friend_link(fn_decl) {
            return ast.redecls_of(fn_decl).any(|r| r != fn_decl && has_same(r));
        }
        std::iter::successors(ast.prev(fn_decl), |&x| ast.prev(x)).any(has_same)
    }

    #[allow(clippy::too_many_lines, reason = "visits every declaration slot and side map")]
    fn seed_decl(&mut self, d: DeclId, recurse_owned: bool) {
        if recurse_owned {
            let idx = d.index() as usize;
            let Some(slot) = self.decls.get_mut(idx) else { return };
            if *slot {
                return;
            }
            *slot = true;
            if self.track_touched {
                self.touched_decls.push(idx);
            }
        }
        let ast = self.ast;
        let n = ast.decls.get(d);
        if let Some(t) = n.ty() {
            self.mark_qual(t);
        }
        if let Some(&t) = ast.decls.cold.written_decl_type.get(d) {
            self.mark_qual(t);
        }
        if let Some(&t) = ast.decls.cold.conversion_spec_target.get(d) {
            self.mark_qual(t);
        }
        if let Some(&q) = ast.decls.cold.decl_qualifier.get(d) {
            self.mark_nns(q);
        }
        if let Some(&e) = ast.decls.cold.delete_message.get(d) {
            self.mark_expr(e);
        }
        if let Some(&e) = ast.decls.cold.explicit_expr.get(d) {
            self.mark_expr(e);
        }
        if let Some(&e) = ast.decls.cold.dtor_delete_this.get(d) {
            self.mark_expr(e);
        }
        if let Some(&e) = ast.decls.cold.alignment.get(d) {
            self.mark_expr(e);
        }
        if let Some(&e) = ast.decls.cold.binding_expr.get(d) {
            self.mark_expr(e);
        }
        if let Some(&e) = ast.decls.cold.compound_literal.get(d) {
            self.mark_expr(e);
        }
        if let Some(&cs) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(cs) {
                self.mark_stmt(s);
            }
        }
        for ci in ast.ctor_inits(d) {
            self.mark_expr(ci.init);
            if matches!(ci.kind, CtorInitKind::Base | CtorInitKind::VirtualBase)
                && let Some(t) = TypeId::from_raw(ci.target)
            {
                self.mark_type(t);
            }
        }
        if let Some(f) = ast.decls.function(d) {
            if let Some(b) = f.body {
                self.mark_stmt(b);
            }
            if recurse_owned {
                for p in ast.lists.iter::<DeclId>(f.params) {
                    self.seed_decl(p, true);
                }
            }
        }
        if let Some(v) = ast.decls.var(d) {
            if let Some(e) = v.init {
                self.mark_expr(e);
            }
            if self.follow_cross_decl
                && let VarEvalState::Value(c) = v.eval.state()
            {
                self.mark_const(c);
            }
        }
        if let Some(p) = ast.decls.param(d) {
            if let Some(e) = p.default_arg
                && (self.follow_cross_decl || !self.is_inherited_param_default(d, p.index, e))
            {
                self.mark_expr(e);
            }
            if let Some(t) = p.original_ty {
                self.mark_qual(t);
            }
        }
        if let Some(f) = ast.decls.field(d) {
            if let Some(e) = f.bit_width {
                self.mark_expr(e);
            }
            if let Some(e) = f.init {
                self.mark_expr(e);
            }
        }
        if let Some(e) = ast.decls.enumerator(d) {
            if let Some(init) = e.init {
                self.mark_expr(init);
            }
            if self.follow_cross_decl
                && let Some(c) = e.value
            {
                self.mark_const(c);
            }
        }
        if let Some(en) = ast.decls.enumeration(d)
            && let Some(t) = en.int_type
        {
            self.mark_qual(t);
        }
        if self.follow_cross_decl
            && let Some(lt) = ast.decls.lifetime_extended(d)
            && let Some(c) = lt.value
        {
            self.mark_const(c);
        }
        if let Some(sa) = ast.decls.static_assert(d) {
            self.mark_expr(sa.cond);
            if let Some(m) = sa.message {
                self.mark_expr(m);
            }
        }
        if let Some(e) = ast.file_scope_asm_string(d) {
            self.mark_expr(e);
        }
        if n.kind() == crate::decl::DeclKind::Friend {
            match ast.decls.friend_target(d) {
                FriendTarget::Type { ty, .. } => self.mark_qual(ty),
                FriendTarget::Decl(target)
                    if recurse_owned
                        && ast.decls.get(target).misc().friend()
                            != crate::decl::FriendKind::None
                        && ast.decls.lexical_ctx(target) == n.ctx() =>
                {
                    self.seed_decl(target, true);
                }
                FriendTarget::Decl(_) => {}
            }
            if let Some(row) = ast.decls.friend_form_row(d) {
                if let Some(q) = row.qualifier {
                    self.mark_nns(q);
                }
                if let Some(args) = row.args {
                    self.mark_args(args);
                }
                if let Some(req) = row.requires {
                    self.mark_expr(req);
                }
                for h in ast.lists.iter::<TemplateParamListId>(row.heads) {
                    self.mark_template_param_list(h, 0);
                }
            }
        }
        if ast.decls.record(d).is_some() {
            let first = ast.first(d);
            for (i, b) in ast.decls.bases(d, &ast.lists).enumerate() {
                self.mark_qual(b.ty);
                for a in ast.lists.iter::<AnnId>(ast.annots.of_base(first, i as u32)) {
                    self.mark_annot(a);
                }
            }
        }
        if let Some(info) = ast.template_info(d) {
            if let Some(c) = info.constraint {
                self.mark_expr(c);
            }
            if recurse_owned {
                self.mark_template_param_list(info.params, 0);
                if let Some(pat) = info.pattern {
                    self.seed_decl(pat, true);
                }
            } else {
                let pl = ast.templates.param_list(info.params);
                if let Some(r) = pl.requires {
                    self.mark_expr(r);
                }
            }
        }
        if let Some(parm) = ast.template_parm(d) {
            if let Some(c) = parm.constraint {
                self.mark_expr(c);
            }
            if let Some(p) = parm.params {
                self.mark_template_param_list(p, 0);
            }
        }
        if let Some((_, spec)) = ast.spec_info(d) {
            self.mark_args(spec.args);
        }
        if let Some(args) = ast.templates.args_as_written(d) {
            self.mark_args(args);
        }
        if let Some(extra) = ast.templates.spec_written_args_extra(d) {
            for &(_, args) in extra {
                self.mark_args(args);
            }
        }
        for (_, nns) in ast.explicit_inst_qualifiers(d) {
            if let Some(q) = nns {
                self.mark_nns(q);
            }
        }
        for (_, ty) in ast.explicit_inst_written_types(d) {
            self.mark_qual(ty);
        }
        if let Some((_, ps)) = ast.partial_spec_info(d) {
            self.mark_args(ps.args);
            if recurse_owned {
                self.mark_template_param_list(ps.params, 0);
            } else {
                let pl = ast.templates.param_list(ps.params);
                if let Some(r) = pl.requires {
                    self.mark_expr(r);
                }
            }
        }
        if let Some(&r) = ast.templates.trailing_requires.get(d) {
            self.mark_expr(r);
        }
        if let Some(&def) = ast.templates.defaults.get(d) {
            self.mark_arg(def);
        }
        if let Some(pmis) = ast.templates.pattern_mem_inits.get(d) {
            for pmi in &pmis.inits {
                if let PatternMemInitId::Type { ty, .. } = pmi.id {
                    self.mark_qual(ty);
                }
                match &pmi.init {
                    PatternMemInitArgs::Paren { args, .. } => {
                        for &e in args {
                            self.mark_expr(e);
                        }
                    }
                    PatternMemInitArgs::List(e) => self.mark_expr(*e),
                }
            }
        }
        if self.follow_cross_decl
            && let Some(c) = ast.templates.param_object_value(d)
        {
            self.mark_const(c);
        }
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            self.mark_attr(a);
        }
        for a in ast.lists.iter::<AnnId>(ast.annots.of_decl(d)) {
            self.mark_annot(a);
        }
    }

    fn drain(&mut self) {
        while !self.expr_stack.is_empty()
            || !self.stmt_stack.is_empty()
            || !self.type_stack.is_empty()
            || !self.const_stack.is_empty()
        {
            while let Some(e) = self.expr_stack.pop() {
                self.visit_expr(e);
            }
            while let Some(s) = self.stmt_stack.pop() {
                self.visit_stmt(s);
            }
            while let Some(t) = self.type_stack.pop() {
                self.visit_type(t);
            }
            while let Some(c) = self.const_stack.pop() {
                self.visit_const(c);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind plus cold maps")]
    fn visit_expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let n = *ast.exprs.get(e);
        // When walking a single declaration (`!follow_cross_decl`), do not
        // walk an expression's computed semantic type (`n.ty()`), which may
        // carry another declaration's `decltype(...)` return type or exception
        // specification (e.g. a `DeclRefExpr` / `CallExpr` naming another
        // function). Only walk `n.ty()` for expression kinds whose written
        // target type lives in `n.ty()` without a cold written-type override
        // (WP-5216).
        let has_written_ty_in_node = match n.kind() {
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr => !ast.exprs.cold.cast_written.contains(e),
            ExprKind::CompoundLiteralExpr => !ast.exprs.cold.compound_literal_written.contains(e),
            ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::ConvertVectorExpr => true,
            _ => false,
        };
        if self.follow_cross_decl || has_written_ty_in_node {
            self.mark_qual(n.ty());
        }

        self.kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut self.kids);
        for i in 0..self.kids.len() {
            let k = self.kids[i];
            if !self.follow_cross_decl && n.kind() == ExprKind::SubstNonTypeTemplateParmExpr {
                let owned = match self.subst_nttp_watermark {
                    Some(wm) => k.index() as usize > wm,
                    None => ast.is_friend_copy(k),
                };
                if !owned {
                    // An instantiation-site `ArgView::Expr` replacement belongs to
                    // the instantiation site, not this declaration.
                    continue;
                }
            }
            self.mark_expr(k);
        }

        match n.kind() {
            ExprKind::PackIndexingExpr => {
                if let Some(a) = ExprId::from_raw(n.a()) {
                    self.mark_expr(a);
                }
                if let Some(b) = ExprId::from_raw(n.b()) {
                    self.mark_expr(b);
                }
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(src) = ast.exprs.opaque_source(e) {
                    self.mark_expr(src);
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, written) = ast.exprs.rewritten_written(e);
                for w in ast.lists.iter::<ExprId>(written) {
                    self.mark_expr(w);
                }
            }
            ExprKind::CoawaitExpr | ExprKind::CoyieldExpr => {
                for item in ast.lists.iter::<ExprId>(ListId::new(n.a())) {
                    self.mark_expr(item);
                }
            }
            ExprKind::StmtExpr => {
                self.mark_stmt(ast.exprs.stmt_expr_body(e));
            }
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                if let Some(b) = l.body {
                    self.mark_stmt(b);
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(rd) = ast.requires_of(e) {
                    for p in ast.lists.iter::<DeclId>(rd.params) {
                        if let Some(t) = ast.decls.get(p).ty() {
                            self.mark_qual(t);
                        }
                    }
                    for &req in ast.templates.requirements(rd) {
                        match req {
                            Requirement::Simple(x) | Requirement::Nested(x) => self.mark_expr(x),
                            Requirement::Type(t, _) => self.mark_qual(t),
                            Requirement::Compound { expr, constraint, .. } => {
                                self.mark_expr(expr);
                                if let Some(c) = constraint {
                                    self.mark_expr(c);
                                }
                            }
                        }
                    }
                }
            }
            ExprKind::CXXDefaultArgExpr => {
                if self.follow_cross_decl {
                    if let Some(x) = ast.default_arg_expr(e) {
                        self.mark_expr(x);
                    }
                    if let Some(x) = ast.exprs.default_arg_rewritten(e) {
                        self.mark_expr(x);
                    }
                    for u in ast.exprs.use_immediates(e) {
                        self.mark_expr(u.invocation);
                        self.mark_const(u.value);
                    }
                }
            }
            ExprKind::CXXDefaultInitExpr => {
                if self.follow_cross_decl {
                    if let Some(x) = ast.default_init_expr(e) {
                        self.mark_expr(x);
                    }
                    if let Some(x) = ast.exprs.default_arg_rewritten(e) {
                        self.mark_expr(x);
                    }
                    for u in ast.exprs.use_immediates(e) {
                        self.mark_expr(u.invocation);
                        self.mark_const(u.value);
                    }
                }
            }
            ExprKind::InitListExpr => {
                if let Some(syn) = ast.exprs.syntactic_list(e) {
                    self.mark_expr(syn);
                }
            }
            ExprKind::CXXNewExpr => {
                self.mark_qual(ast.exprs.new_extra(e).allocated_ty);
            }
            ExprKind::CXXTypeidExpr | ExprKind::UnaryExprOrTypeTraitExpr
                if n.has(ExprFlags::ARG_IS_TYPE) =>
            {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.mark_qual(q);
                }
            }
            ExprKind::VAArgExpr | ExprKind::CXXPseudoDestructorExpr => {
                if let Some(q) = QualType::from_raw(n.b()) {
                    self.mark_qual(q);
                }
            }
            ExprKind::TypeTraitExpr => {
                for &raw in ast.lists.get(ListId::new(n.a())) {
                    if let Some(q) = QualType::from_raw(raw) {
                        self.mark_qual(q);
                    }
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.mark_qual(q);
                }
                if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                    && let Some(dim) = extra.dim
                {
                    self.mark_expr(dim);
                }
            }
            ExprKind::CXXReflectExpr => {
                if n.aux() != Reflectee::DEPENDENT_NAME_TAG {
                    self.mark_reflectee(ast.reflect_operand(e));
                }
                if let Some(r) = ReflectionId::from_raw(n.b()) {
                    self.mark_reflection(r);
                }
            }
            ExprKind::GenericSelectionExpr => {
                if let GenericControl::Type(t, _) = ast.exprs.generic_control(e, &ast.lists) {
                    self.mark_qual(t);
                }
                for assoc in ast.exprs.generic_assocs(e, &ast.lists) {
                    if let Some(t) = assoc.ty {
                        self.mark_qual(t);
                    }
                    self.mark_expr(assoc.expr);
                }
            }
            ExprKind::ConceptSpecializationExpr | ExprKind::SubstNonTypeTemplateParmPackExpr => {
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.mark_args(args);
                }
            }
            ExprKind::DeclRefExpr => {
                if let Some(x) = ast.exprs.decl_ref_extra(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args);
                    }
                }
            }
            ExprKind::MemberExpr => {
                if let Some(x) = ast.exprs.cold.member_extra.get(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args);
                    }
                }
                if let Some(x) = ast.exprs.cold.member_overload.get(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args);
                    }
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.mark_nns(q);
                }
            }
            ExprKind::ConstantExpr => {
                if self.follow_cross_decl
                    && let Some(v) = ast.exprs.constant_value(e)
                {
                    self.mark_const(v);
                }
            }
            ExprKind::SourceLocExpr => {
                if self.follow_cross_decl
                    && let Some(sl) = ast.exprs.cold.source_loc.get(e)
                {
                    self.mark_const(sl.file);
                    self.mark_const(sl.file_name);
                    self.mark_const(sl.function);
                    if let Some(loc) = sl.location {
                        self.mark_const(loc);
                    }
                }
            }
            _ => {}
        }

        // Cold expression side maps and template tables keyed by ExprId.
        if let Some(&t) = ast.exprs.cold.cast_written.get(e) {
            self.mark_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.compound_literal_written.get(e) {
            self.mark_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.dtor_written_type.get(e) {
            self.mark_qual(t);
        }
        if let Some(&t) = ast.exprs.cold.conv_written_type.get(e) {
            self.mark_qual(t);
        }
        if let Some((t, comps)) = ast.exprs.offsetof_pattern(e) {
            self.mark_qual(t);
            for comp in comps {
                if let OffsetofComponent::Index { index, .. } = *comp {
                    self.mark_expr(index);
                }
            }
        }
        if let Some(steps) = ast.exprs.offsetof_layout(e) {
            for step in steps {
                if let OffsetofStep::Index { index, .. } = *step {
                    self.mark_expr(index);
                }
            }
        }
        if let Some((t, _)) = ast.exprs.cold.offsetof_designator.get(e) {
            self.mark_qual(*t);
        }
        if let Some(&args) = ast.exprs.cold.splice_args.get(e) {
            self.mark_args(args);
        }
        if self.follow_cross_decl
            && let Some(&c) = ast.exprs.cold.default_imm.get(e)
        {
            self.mark_const(c);
        }
        if let Some(&args) = ast.templates.expr_targs.get(e) {
            self.mark_args(args);
        }
        if let Some(&q) = ast.templates.expr_nns.get(e) {
            self.mark_nns(q);
        }
        if let Some(&args) = ast.templates.size_of_pack_partial.get(e) {
            self.mark_args(args);
        }
        if self.follow_cross_decl
            && let Some(&orig) = ast.templates.pack_index_origin.get(e)
        {
            self.mark_expr(orig);
        }
        if let Some(&w) = ast.templates.pack_index_written.get(e) {
            self.mark_expr(w);
        }
        if let Some(&(t, _)) = ast.templates.pseudo_dtor_first.get(e) {
            self.mark_qual(t);
        }
        if self.follow_cross_decl
            && let Some(orig) = ast.copy_origin(e)
        {
            self.mark_expr(orig);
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
                    self.mark_stmt(c);
                }
            }
            StmtKind::ExprStmt => self.mark_expr(stmts.expr_stmt_expr(s)),
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                if let Some(st) = i.init {
                    self.mark_stmt(st);
                }
                if let Some(e) = i.cond {
                    self.mark_expr(e);
                }
                if let Some(st) = i.then {
                    self.mark_stmt(st);
                }
                if let Some(st) = i.els {
                    self.mark_stmt(st);
                }
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                if let Some(st) = w.init {
                    self.mark_stmt(st);
                }
                self.mark_expr(w.cond);
                self.mark_stmt(w.body);
            }
            StmtKind::CaseStmt => {
                let c = *stmts.case_data(s);
                self.mark_expr(c.lhs);
                if let Some(e) = c.rhs {
                    self.mark_expr(e);
                }
                self.mark_stmt(c.sub);
            }
            StmtKind::DefaultStmt => self.mark_stmt(stmts.default_sub(s)),
            StmtKind::LabelStmt => self.mark_stmt(stmts.sub_stmt(s)),
            StmtKind::AttributedStmt => {
                for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                    self.mark_attr(a);
                }
                self.mark_stmt(stmts.sub_stmt(s));
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *stmts.loop_data(s);
                if let Some(st) = l.init {
                    self.mark_stmt(st);
                }
                if let Some(e) = l.cond {
                    self.mark_expr(e);
                }
                if let Some(e) = l.inc {
                    self.mark_expr(e);
                }
                if let Some(st) = l.body {
                    self.mark_stmt(st);
                }
            }
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                if let Some(st) = r.init {
                    self.mark_stmt(st);
                }
                if let Some(e) = r.cond {
                    self.mark_expr(e);
                }
                if let Some(e) = r.inc {
                    self.mark_expr(e);
                }
                self.mark_stmt(r.body);
            }
            StmtKind::CXXExpansionStmt => {
                // Visit BOTH the pattern parts and the expanded prelude/expansions.
                let x = *stmts.expansion_data(s);
                if let Some(st) = x.init {
                    self.mark_stmt(st);
                }
                for e in lists.iter::<ExprId>(x.exprs) {
                    self.mark_expr(e);
                }
                if let Some(e) = x.range_init {
                    self.mark_expr(e);
                }
                self.mark_stmt(x.body);
                for st in lists.iter::<StmtId>(x.prelude) {
                    self.mark_stmt(st);
                }
                for st in lists.iter::<StmtId>(x.expansions) {
                    self.mark_stmt(st);
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = stmts.return_value(s) {
                    self.mark_expr(e);
                }
            }
            StmtKind::IndirectGotoStmt => self.mark_expr(stmts.indirect_goto_target(s)),
            StmtKind::ContractAssertStmt => self.mark_expr(stmts.contract_cond(s)),
            StmtKind::CoreturnStmt => {
                if let Some(e) = stmts.coreturn_operand(s) {
                    self.mark_expr(e);
                }
                if let Some(e) = stmts.coreturn_promise_call(s) {
                    self.mark_expr(e);
                }
            }
            StmtKind::CoroutineBodyStmt => {
                let c = *stmts.coroutine_body(s);
                self.mark_stmt(c.body);
                self.mark_stmt(c.promise_stmt);
                self.mark_expr(c.init_suspend);
                self.mark_expr(c.final_suspend);
                if let Some(st) = c.on_exception {
                    self.mark_stmt(st);
                }
                if let Some(st) = c.on_fallthrough {
                    self.mark_stmt(st);
                }
                self.mark_expr(c.allocate);
                self.mark_expr(c.deallocate);
                self.mark_expr(c.return_value);
                if let Some(st) = c.return_stmt {
                    self.mark_stmt(st);
                }
                if let Some(st) = c.return_on_alloc_failure {
                    self.mark_stmt(st);
                }
                for m in lists.iter::<StmtId>(c.param_moves) {
                    self.mark_stmt(m);
                }
            }
            StmtKind::GCCAsmStmt => {
                for op in stmts.asm_operands(s) {
                    self.mark_expr(op.expr);
                }
            }
            StmtKind::CXXTryStmt => {
                self.mark_stmt(stmts.try_block(s));
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    self.mark_stmt(h);
                }
            }
            StmtKind::CXXCatchStmt => self.mark_stmt(stmts.catch_block(s)),
            StmtKind::DeclStmt => {
                if !self.follow_cross_decl {
                    for d in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                        self.seed_decl(d, true);
                    }
                }
            }
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per type kind")]
    fn visit_type(&mut self, t: TypeId) {
        let types = &self.ast.types;
        if let Some(&proto) = types.exc_protos.get(&t) {
            self.mark_func_proto(&proto);
        }
        if self.follow_cross_decl {
            if let Some(&args) = types.arg_origins.get(&t) {
                self.mark_args(args);
            }
            if let Some(&e) = types.expr_origins.get(&t) {
                self.mark_expr(e);
            }
            if let Some(&args) = types.alias_converted.get(&t) {
                self.mark_args(args);
            }
        }
        let mark_operand = |r: &mut Self, o: ExprOperand| match o {
            ExprOperand::Expr(e) => r.mark_expr(e),
            ExprOperand::Profile(p) => {
                if r.follow_cross_decl
                    && let Some(e) = r.ast.types.profile_expr(p)
                {
                    r.mark_expr(e);
                }
            }
        };
        match types.view(t) {
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::PackExpansion { pattern: x, .. } => self.mark_qual(x),
            TypeView::InjectedClassName { injected: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. } => {
                if self.follow_cross_decl {
                    self.mark_qual(x);
                }
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.mark_expr(e);
                }
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.mark_qual(elem);
                if let Some(e) = size_expr {
                    self.mark_expr(e);
                }
            }
            TypeView::QualifiedArray { base, .. } => self.mark_type(base),
            TypeView::MemberPointer { pointee, class } => {
                self.mark_qual(pointee);
                self.mark_type(class);
            }
            TypeView::ConstantArray(a) => {
                self.mark_qual(a.elem);
                if let Some(e) = a.size_expr {
                    self.mark_expr(e);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.mark_qual(elem);
                self.mark_expr(size);
            }
            TypeView::DependentBitInt { width, .. } => mark_operand(self, width),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.mark_qual(elem);
                mark_operand(self, size);
            }
            TypeView::Function(p) => self.mark_func_proto(&p),
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.mark_nns(n);
                }
                self.mark_qual(named);
            }
            TypeView::DependentName { nns, .. } => self.mark_nns(nns),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.mark_nns(nns);
                self.mark_args(args);
            }
            TypeView::TemplateSpecialization { args, underlying, .. } => {
                self.mark_args(args);
                if self.follow_cross_decl
                    && let Some(u) = underlying
                {
                    self.mark_qual(u);
                }
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => {
                if self.follow_cross_decl {
                    self.mark_args(pack);
                }
            }
            TypeView::PackIndexing { pattern, index, selected } => {
                self.mark_qual(pattern);
                mark_operand(self, index);
                if self.follow_cross_decl
                    && let Some(r) = selected
                {
                    self.mark_qual(r);
                }
            }
            TypeView::Decltype { expr, underlying } => {
                self.mark_expr(expr);
                if self.follow_cross_decl {
                    self.mark_qual(underlying);
                }
            }
            TypeView::DependentDecltype(p) => {
                if self.follow_cross_decl
                    && let Some(e) = types.profile_expr(p)
                {
                    self.mark_expr(e);
                }
            }
            TypeView::TypeOf { operand, underlying, .. } => {
                match operand {
                    TypeOfOperand::Expr(e) => self.mark_expr(e),
                    TypeOfOperand::Type(ty) => self.mark_qual(ty),
                    TypeOfOperand::Profile(p) => {
                        if self.follow_cross_decl
                            && let Some(e) = types.profile_expr(p)
                        {
                            self.mark_expr(e);
                        }
                    }
                }
                if self.follow_cross_decl
                    && let Some(u) = underlying
                {
                    self.mark_qual(u);
                }
            }
            TypeView::UnaryTransform { base, result, .. } => {
                self.mark_qual(base);
                if self.follow_cross_decl
                    && let Some(u) = result
                {
                    self.mark_qual(u);
                }
            }
            TypeView::Auto { deduced, args, .. } => {
                if self.follow_cross_decl
                    && let Some(d) = deduced
                {
                    self.mark_qual(d);
                }
                if let Some(a) = args {
                    self.mark_args(a);
                }
            }
            TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                if self.follow_cross_decl
                    && let Some(d) = deduced
                {
                    self.mark_qual(d);
                }
            }
            TypeView::Attributed { modified, equivalent, .. } => {
                self.mark_qual(modified);
                if self.follow_cross_decl {
                    self.mark_qual(equivalent);
                }
            }
            TypeView::Decayed { original, adjusted } => {
                self.mark_qual(original);
                if self.follow_cross_decl {
                    self.mark_qual(adjusted);
                }
            }
            TypeView::Splice { operand, designated } => {
                mark_operand(self, operand);
                if self.follow_cross_decl
                    && let Some(u) = designated
                {
                    self.mark_qual(u);
                }
            }
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::Record { .. }
            | TypeView::Enum { .. }
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::UnresolvedUsing(_) => {}
        }
    }

    fn visit_const(&mut self, c: ConstValueId) {
        let mark_base = |r: &mut Self, base: PtrBase| match base {
            PtrBase::StringLit { origin, .. } | PtrBase::Label { origin, .. } => {
                r.mark_expr(origin);
            }
            PtrBase::LabelDiff { plus, minus, .. } => {
                r.mark_expr(plus);
                r.mark_expr(minus);
            }
            PtrBase::Const(inner) => r.mark_const(inner),
            PtrBase::TypeInfo(ty) => r.mark_qual(ty),
            PtrBase::Decl(_) | PtrBase::Function(_) | PtrBase::Temporary(_) | PtrBase::Absolute => {
            }
        };
        match self.ast.consts.get(c) {
            ConstValue::Scalar(s) => match s {
                Scalar::Pointer { ty, base, designated, .. } => {
                    self.mark_qual(ty);
                    mark_base(self, base);
                    if let Some(d) = designated {
                        self.mark_qual(d);
                    }
                }
                Scalar::Reflection { ty, id, .. } => {
                    self.mark_qual(ty);
                    self.mark_reflection(id);
                }
                Scalar::Int { ty, .. }
                | Scalar::Bool { ty, .. }
                | Scalar::Float { ty, .. }
                | Scalar::Null { ty, .. }
                | Scalar::MemberPtr { ty, .. } => self.mark_qual(ty),
            },
            ConstValue::Aggregate(img) => {
                self.mark_qual(img.ty);
                for rel in img.relocs {
                    self.mark_const(rel.value);
                }
            }
        }
    }
}

impl Ast {
    /// Returns a 1-based bitmap (indexed by `e.index() as usize`) of every
    /// [`ExprId`] reachable from any root in this AST: all declarations
    /// (bodies, initializers, default arguments, constraints, contracts,
    /// constructor initializers, attributes, annotations), reachable
    /// statements, reachable types (including profiles, `noexcept(e)`, and
    /// template arguments), constant values, and cold/side maps.
    pub fn reachable_exprs(&self) -> Vec<bool> {
        let mut r = Reach::new(self, true);
        r.seed_roots();
        r.drain();
        r.exprs
    }

    /// Every reachable [`ExprId`] in `self.exprs` (`1..=self.exprs.len()`),
    /// in ascending id order, annotated with [`ReachableExpr::is_copy`] and
    /// [`ReachableExpr::copy_origin`] (spec/ast.md §5.1, §23.4.2; WP-5216).
    pub fn reachable_expr_entries(&self) -> Vec<ReachableExpr> {
        let seen = self.reachable_exprs();
        (1..=self.exprs.len())
            .filter(|&i| seen[i])
            .map(|i| {
                let expr = ExprId::new(i as u32);
                let is_copy = self.is_friend_copy(expr);
                let copy_origin = self.copy_origin(expr);
                ReachableExpr { expr, is_copy, copy_origin }
            })
            .collect()
    }

    /// Every [`ExprId`] reachable directly from declaration `decl` (including,
    /// for a `Friend`, its owned target declaration or type, own
    /// template-heads, pattern, parameters, types, constraints, and
    /// attributes; without crossing into another declaration's canonical
    /// profile, typedef/using underlying type, inherited parameter default
    /// argument, computed expression result type, instantiation-site template
    /// argument replacement, deduced type, evaluated constant value, or
    /// `copy_origin`), in ascending id order, annotated with
    /// [`ReachableExpr::is_copy`] and [`ReachableExpr::copy_origin`]
    /// (spec/ast.md §5.1, §23.4.2; WP-5216).
    pub fn decl_reachable_exprs(&self, decl: DeclId) -> Vec<ReachableExpr> {
        let mut r = Reach::new(self, false);
        r.seed_decl(decl, true);
        r.drain();
        (1..=self.exprs.len())
            .filter(|&i| r.exprs[i])
            .map(|i| {
                let expr = ExprId::new(i as u32);
                let is_copy = self.is_friend_copy(expr);
                let copy_origin = self.copy_origin(expr);
                ReachableExpr { expr, is_copy, copy_origin }
            })
            .collect()
    }

    /// Every [`ExprId`] in `self.exprs` (`1..=self.exprs.len()`) not reached
    /// by [`Ast::reachable_exprs`], in ascending id order.
    pub fn unreachable_exprs(&self) -> Vec<ExprId> {
        let seen = self.reachable_exprs();
        (1..=self.exprs.len()).filter(|&i| !seen[i]).map(|i| ExprId::new(i as u32)).collect()
    }
}
