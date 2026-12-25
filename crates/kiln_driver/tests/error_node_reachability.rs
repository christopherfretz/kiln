//! Contract tests for error-marked expressions (`ExprDeps::ERROR`,
//! `RecoveryExpr`) and error types (`QualType::ERROR` / `BuiltinType::Error` /
//! `TypeView::Invalid`) in error-free complete translation units
//! (spec/ast.md §5.1, §4.1).
#![forbid(unsafe_code)]

mod scratch;
mod toolchain;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::consts::{ConstValue, PtrBase, Scalar};
use kiln_ast::decl::{
    CtorInitKind, DeclFlags, DeclKind, FriendTarget, SubstFailedKind, VarEvalState,
};
use kiln_ast::expr::{
    ExprDeps, ExprFlags, ExprKind, GenericControl, OffsetofComponent, OffsetofStep,
};
use kiln_ast::ids::{
    AnnId, ArgListId, AttrId, ConstValueId, DeclId, ExprId, ListId, NnsId, QualType, RawId,
    ReflectionId, StmtId, TemplateParamListId, TypeId,
};
use kiln_ast::odr_uses::OdrUseState;
use kiln_ast::reflect::Reflectee;
use kiln_ast::roles::{Role, Words, attr_roles};
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::{PatternMemInitArgs, PatternMemInitId, Requirement};
use kiln_ast::types::{
    ArgView, BuiltinType, ExcSpec, ExprOperand, FuncProto, Nns, NoexceptValue, TemplateArg,
    TypeOfOperand, TypeView,
};
use kiln_ast::written_refs::{PatternNode, TokenLessCause};
use kiln_driver::front_end::{FrontEndOptions, UnitEnd, run_front_end};
use kiln_source::SourceManager;
use scratch::scratch;

/// Exact Rule 2 predicate (spec/ast.md §5.1): a declaration that belongs to a
/// no-entity failed substitution (`Ast::in_failed_substitution`, kinds 1/2/3/5)
/// or is itself self-marked `OtherTrapped` (kind 6).
fn is_rule2_error_type_root(ast: &Ast, d: DeclId) -> bool {
    ast.in_failed_substitution(d)
        || ast.decls.subst_failed(d) == Some(SubstFailedKind::OtherTrapped)
}

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stdout, stderr)
}

#[derive(Clone, Debug)]
struct Provenance {
    root_decl: Option<DeclId>,
    via: String,
}

/// Mirror of `crates/kiln_ast/src/reach.rs` that records both reachable
/// expressions and reachable types together with their root declaration.
struct AuditWalk<'a> {
    ast: &'a Ast,
    skip_failed_subst: bool,
    expr_prov: HashMap<ExprId, Provenance>,
    stmt_prov: HashMap<StmtId, Provenance>,
    type_prov: HashMap<TypeId, Provenance>,
    const_prov: HashMap<ConstValueId, Provenance>,
    expr_stack: Vec<ExprId>,
    stmt_stack: Vec<StmtId>,
    type_stack: Vec<TypeId>,
    const_stack: Vec<ConstValueId>,
    kids: Vec<ExprId>,
}

impl<'a> AuditWalk<'a> {
    fn new(ast: &'a Ast, skip_failed_subst: bool) -> Self {
        Self {
            ast,
            skip_failed_subst,
            expr_prov: HashMap::new(),
            stmt_prov: HashMap::new(),
            type_prov: HashMap::new(),
            const_prov: HashMap::new(),
            expr_stack: Vec::new(),
            stmt_stack: Vec::new(),
            type_stack: Vec::new(),
            const_stack: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn mark_expr_new(&mut self, e: ExprId, prov: Provenance) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.expr_prov.entry(e) {
            v.insert(prov);
            self.expr_stack.push(e);
        }
    }

    fn mark_stmt_new(&mut self, s: StmtId, prov: Provenance) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.stmt_prov.entry(s) {
            v.insert(prov);
            self.stmt_stack.push(s);
        }
    }

    fn mark_type_new(&mut self, t: TypeId, prov: Provenance) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.type_prov.entry(t) {
            v.insert(prov);
            self.type_stack.push(t);
        }
    }

    fn mark_qual(&mut self, q: QualType, prov: Provenance) {
        self.mark_type_new(q.ty(), prov);
    }

    fn mark_const_new(&mut self, c: ConstValueId, prov: Provenance) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.const_prov.entry(c) {
            v.insert(prov);
            self.const_stack.push(c);
        }
    }

    fn mark_nns(&mut self, mut n: NnsId, prov: &Provenance) {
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
                    self.mark_qual(ty, prov.clone());
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Splice(e) => {
                    self.mark_expr_new(e, prov.clone());
                    break;
                }
            }
        }
    }

    fn mark_arg(&mut self, a: TemplateArg, prov: &Provenance) {
        match a.view() {
            ArgView::Type(t) => self.mark_qual(t, prov.clone()),
            ArgView::Expr { expr, profile } => {
                self.mark_expr_new(expr, prov.clone());
                if let Some(p) = profile
                    && let Some(e) = self.ast.types.profile_expr(p)
                {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            ArgView::Profile(p) => {
                if let Some(e) = self.ast.types.profile_expr(p) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            ArgView::Value { value, ty } => {
                self.mark_const_new(value, prov.clone());
                self.mark_qual(ty, prov.clone());
            }
            ArgView::Pack(l) => self.mark_args(l, prov),
            ArgView::Template(_) | ArgView::TemplateExpansion { .. } | ArgView::Null => {}
        }
    }

    fn mark_args(&mut self, args: ArgListId, prov: &Provenance) {
        let mut stack = vec![args];
        while let Some(l) = stack.pop() {
            for &a in self.ast.types.args(l) {
                match a.view() {
                    ArgView::Pack(inner) => stack.push(inner),
                    _ => self.mark_arg(a, prov),
                }
            }
        }
    }

    fn mark_attr(&mut self, a: AttrId, prov: &Provenance) {
        let n = *self.ast.attrs.get(a);
        let Some(roles) = attr_roles(n.kind) else {
            return;
        };
        let words = Words { flags: n.flags, aux: 0, a: n.a, b: n.b };
        self.mark_attr_word(&roles.a, words, n.a, prov);
        self.mark_attr_word(&roles.b, words, n.b, prov);
    }

    fn mark_attr_word(&mut self, role: &Role, words: Words, val: u32, prov: &Provenance) {
        match role.resolve(words) {
            Role::Expr => {
                if let Some(e) = ExprId::from_raw(val) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            Role::Opt(inner) => {
                if val != 0 {
                    self.mark_attr_word(inner, words, val, prov);
                }
            }
            Role::List(inner) => {
                if let Some(l) = ListId::from_raw(val) {
                    match inner.resolve(words) {
                        Role::Expr => {
                            for e in self.ast.lists.iter::<ExprId>(l) {
                                self.mark_expr_new(e, prov.clone());
                            }
                        }
                        Role::Type => {
                            for raw in self.ast.lists.get(l) {
                                if let Some(q) = QualType::from_raw(*raw) {
                                    self.mark_qual(q, prov.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Role::Type => {
                if let Some(q) = QualType::from_raw(val) {
                    self.mark_qual(q, prov.clone());
                }
            }
            Role::TypeId => {
                if let Some(t) = TypeId::from_raw(val) {
                    self.mark_type_new(t, prov.clone());
                }
            }
            _ => {}
        }
    }

    fn mark_template_param_list(
        &mut self,
        list: TemplateParamListId,
        depth: u32,
        prov: &Provenance,
    ) {
        if depth > 64 {
            return;
        }
        let ast = self.ast;
        let pl = ast.templates.param_list(list);
        if let Some(r) = pl.requires {
            self.mark_expr_new(r, prov.clone());
        }
        for p in ast.lists.iter::<DeclId>(pl.params) {
            if let Some(t) = ast.decls.get(p).ty() {
                self.mark_qual(t, prov.clone());
            }
            if let Some(parm) = ast.template_parm(p) {
                if let Some(c) = parm.constraint {
                    self.mark_expr_new(c, prov.clone());
                }
                if let Some(inner) = parm.params {
                    self.mark_template_param_list(inner, depth + 1, prov);
                }
            }
            if let Some(&def) = ast.templates.defaults.get(p) {
                self.mark_arg(def, prov);
            }
        }
    }

    fn mark_annot(&mut self, a: AnnId, prov: &Provenance) {
        let n = *self.ast.annots.get(a);
        self.mark_expr_new(n.expr, prov.clone());
        self.mark_qual(n.written_type, prov.clone());
        if let Some(v) = n.value {
            self.mark_const_new(v, prov.clone());
        }
    }

    fn mark_reflectee(&mut self, r: Reflectee, prov: &Provenance) {
        match r {
            Reflectee::Type(t) => self.mark_qual(t, prov.clone()),
            Reflectee::Value(c) | Reflectee::Object(c) => self.mark_const_new(c, prov.clone()),
            Reflectee::Annotation(a) => self.mark_annot(a, prov),
            Reflectee::DataMemberSpec(dms) => {
                if let Some(d) = self.ast.reflections.dms(dms) {
                    self.mark_qual(d.ty, prov.clone());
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

    fn mark_reflection(&mut self, id: ReflectionId, prov: &Provenance) {
        let r = self.ast.reflections.get(id);
        self.mark_reflectee(r, prov);
    }

    fn mark_func_proto(&mut self, ty: TypeId, p: &FuncProto, prov: &Provenance) {
        self.mark_qual(p.ret(), prov.clone());
        for &param in self.ast.types.params(p) {
            self.mark_qual(param, prov.clone());
        }
        match self.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr, value } => {
                self.mark_expr_new(expr, prov.clone());
                if let NoexceptValue::Dependent(exc_prof) = value
                    && let Some(e) = self.ast.types.profile_expr(exc_prof)
                {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            ExcSpec::DependentNoexcept(exc_prof) => {
                if let Some(e) = self.ast.types.expr_origin(ty, exc_prof) {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = self.ast.types.profile_expr(exc_prof) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            ExcSpec::Dynamic(tl) => {
                for &t in self.ast.types.type_list_types(tl) {
                    self.mark_qual(t, prov.clone());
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

    #[allow(clippy::too_many_lines, reason = "mirrors reach.rs seed_roots")]
    fn seed_roots(&mut self) {
        let ast = self.ast;
        if let Some(e) = ast.types.vla_star_bound {
            self.mark_expr_new(e, Provenance { root_decl: None, via: "vla_star_bound".into() });
        }
        for (_, site) in ast.contract_sites.iter() {
            let p = Provenance { root_decl: None, via: "contract_site".into() };
            self.mark_const_new(site.file, p.clone());
            self.mark_const_new(site.function, p.clone());
            self.mark_const_new(site.comment, p);
        }
        for d in ast.decls.ids() {
            if self.skip_failed_subst && is_rule2_error_type_root(ast, d) {
                continue;
            }
            let p = |slot: &str| Provenance { root_decl: Some(d), via: slot.to_owned() };
            let n = ast.decls.get(d);
            if let Some(t) = n.ty() {
                self.mark_qual(t, p("decl.ty"));
            }
            if let Some(&t) = ast.decls.cold.written_decl_type.get(d) {
                self.mark_qual(t, p("decl.written_decl_type"));
            }
            if let Some(&t) = ast.decls.cold.conversion_spec_target.get(d) {
                self.mark_qual(t, p("decl.conversion_spec_target"));
            }
            if let Some(&q) = ast.decls.cold.decl_qualifier.get(d) {
                self.mark_nns(q, &p("decl.qualifier"));
            }
            if let Some(&e) = ast.decls.cold.delete_message.get(d) {
                self.mark_expr_new(e, p("decl.delete_message"));
            }
            if let Some(&e) = ast.decls.cold.explicit_expr.get(d) {
                self.mark_expr_new(e, p("decl.explicit_expr"));
            }
            if let Some(&l) = ast.decls.cold.eval_loops.get(d) {
                for e in ast.lists.iter::<ExprId>(l) {
                    self.mark_expr_new(e, p("decl.eval_loops"));
                }
            }
            if let Some(&e) = ast.decls.cold.dtor_delete_this.get(d) {
                self.mark_expr_new(e, p("decl.dtor_delete_this"));
            }
            if let Some(&e) = ast.decls.cold.alignment.get(d) {
                self.mark_expr_new(e, p("decl.alignment"));
            }
            if let Some(&e) = ast.decls.cold.binding_expr.get(d) {
                self.mark_expr_new(e, p("decl.binding_expr"));
            }
            if let Some(&e) = ast.decls.cold.compound_literal.get(d) {
                self.mark_expr_new(e, p("decl.compound_literal"));
            }
            if let Some(&cs) = ast.decls.cold.contracts.get(d) {
                for s in ast.lists.iter::<StmtId>(cs) {
                    self.mark_stmt_new(s, p("decl.contracts"));
                }
            }
            for ci in ast.ctor_inits(d) {
                self.mark_expr_new(ci.init, p("decl.ctor_init"));
                if matches!(ci.kind, CtorInitKind::Base | CtorInitKind::VirtualBase)
                    && let Some(t) = TypeId::from_raw(ci.target)
                {
                    self.mark_type_new(t, p("decl.ctor_init_base"));
                }
            }
            if let Some(f) = ast.decls.function(d)
                && let Some(b) = f.body
            {
                self.mark_stmt_new(b, p("fn.body"));
            }
            if let Some(v) = ast.decls.var(d) {
                if let Some(e) = v.init {
                    self.mark_expr_new(e, p("var.init"));
                }
                if let VarEvalState::Value(c) = v.eval.state() {
                    self.mark_const_new(c, p("var.eval"));
                }
            }
            if let Some(param) = ast.decls.param(d) {
                if let Some(e) = param.default_arg {
                    self.mark_expr_new(e, p("param.default_arg"));
                }
                if let Some(t) = param.original_ty {
                    self.mark_qual(t, p("param.original_ty"));
                }
            }
            if let Some(f) = ast.decls.field(d) {
                if let Some(e) = f.bit_width {
                    self.mark_expr_new(e, p("field.bit_width"));
                }
                if let Some(e) = f.init {
                    self.mark_expr_new(e, p("field.init"));
                }
            }
            if let Some(e) = ast.decls.enumerator(d) {
                if let Some(init) = e.init {
                    self.mark_expr_new(init, p("enum.init"));
                }
                if let Some(c) = e.value {
                    self.mark_const_new(c, p("enum.value"));
                }
            }
            if let Some(en) = ast.decls.enumeration(d)
                && let Some(t) = en.int_type
            {
                self.mark_qual(t, p("enum.int_type"));
            }
            if let Some(lt) = ast.decls.lifetime_extended(d)
                && let Some(c) = lt.value
            {
                self.mark_const_new(c, p("lifetime_extended.value"));
            }
            if let Some(sa) = ast.decls.static_assert(d) {
                self.mark_expr_new(sa.cond, p("static_assert.cond"));
                if let Some(m) = sa.message {
                    self.mark_expr_new(m, p("static_assert.message"));
                }
            }
            if let Some(e) = ast.file_scope_asm_string(d) {
                self.mark_expr_new(e, p("file_scope_asm"));
            }
            if n.kind() == DeclKind::Friend {
                if let FriendTarget::Type { ty, .. } = ast.decls.friend_target(d) {
                    self.mark_qual(ty, p("friend.target_ty"));
                }
                if let Some(row) = ast.decls.friend_form_row(d) {
                    if let Some(q) = row.qualifier {
                        self.mark_nns(q, &p("friend.qualifier"));
                    }
                    if let Some(args) = row.args {
                        self.mark_args(args, &p("friend.args"));
                    }
                    if let Some(req) = row.requires {
                        self.mark_expr_new(req, p("friend.requires"));
                    }
                    for h in ast.lists.iter::<TemplateParamListId>(row.heads) {
                        self.mark_template_param_list(h, 0, &p("friend.heads"));
                    }
                }
            }
            if ast.decls.record(d).is_some() {
                let first = ast.first(d);
                for (i, b) in ast.decls.bases(d, &ast.lists).enumerate() {
                    self.mark_qual(b.ty, p("record.base"));
                    for a in ast.lists.iter::<AnnId>(ast.annots.of_base(first, i as u32)) {
                        self.mark_annot(a, &p("record.base_annot"));
                    }
                }
            }
            if let Some(info) = ast.template_info(d) {
                if let Some(c) = info.constraint {
                    self.mark_expr_new(c, p("template.constraint"));
                }
                let pl = ast.templates.param_list(info.params);
                if let Some(r) = pl.requires {
                    self.mark_expr_new(r, p("template.params.requires"));
                }
            }
            if let Some(parm) = ast.template_parm(d) {
                if let Some(c) = parm.constraint {
                    self.mark_expr_new(c, p("tparm.constraint"));
                }
                if let Some(pl) = parm.params {
                    self.mark_template_param_list(pl, 0, &p("tparm.params"));
                }
            }
            if let Some((_, spec)) = ast.spec_info(d) {
                self.mark_args(spec.args, &p("spec.args"));
            }
            if let Some(args) = ast.templates.args_as_written(d) {
                self.mark_args(args, &p("spec.args_as_written"));
            }
            if let Some(extra) = ast.templates.spec_written_args_extra(d) {
                for &(_, args) in extra {
                    self.mark_args(args, &p("spec.written_args_extra"));
                }
            }
            for (_, nns) in ast.explicit_inst_qualifiers(d) {
                if let Some(q) = nns {
                    self.mark_nns(q, &p("explicit_inst.qualifier"));
                }
            }
            for (_, ty) in ast.explicit_inst_written_types(d) {
                self.mark_qual(ty, p("explicit_inst.written_ty"));
            }
            if let Some((_, ps)) = ast.partial_spec_info(d) {
                self.mark_args(ps.args, &p("partial_spec.args"));
                let pl = ast.templates.param_list(ps.params);
                if let Some(r) = pl.requires {
                    self.mark_expr_new(r, p("partial_spec.requires"));
                }
            }
            if let Some(&r) = ast.templates.trailing_requires.get(d) {
                self.mark_expr_new(r, p("decl.trailing_requires"));
            }
            if let Some(&def) = ast.templates.defaults.get(d) {
                self.mark_arg(def, &p("tparm.default"));
            }
            if let Some(pmis) = ast.templates.pattern_mem_inits.get(d) {
                for pmi in &pmis.inits {
                    if let PatternMemInitId::Type { ty, .. } = pmi.id {
                        self.mark_qual(ty, p("pattern_mem_init.ty"));
                    }
                    match &pmi.init {
                        PatternMemInitArgs::Paren { args, .. } => {
                            for &e in args {
                                self.mark_expr_new(e, p("pattern_mem_init.arg"));
                            }
                        }
                        PatternMemInitArgs::List(e) => {
                            self.mark_expr_new(*e, p("pattern_mem_init.list"));
                        }
                    }
                }
            }
            if let Some(c) = ast.templates.param_object_value(d) {
                self.mark_const_new(c, p("tparm.param_object"));
            }
            for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
                self.mark_attr(a, &p("decl.attr"));
            }
            for a in ast.lists.iter::<AnnId>(ast.annots.of_decl(d)) {
                self.mark_annot(a, &p("decl.annot"));
            }
        }
    }

    fn drain(&mut self) {
        while !self.expr_stack.is_empty()
            || !self.stmt_stack.is_empty()
            || !self.type_stack.is_empty()
            || !self.const_stack.is_empty()
        {
            while let Some(e) = self.expr_stack.pop() {
                let prov = self.expr_prov[&e].clone();
                self.visit_expr(e, &prov);
            }
            while let Some(s) = self.stmt_stack.pop() {
                let prov = self.stmt_prov[&s].clone();
                self.visit_stmt(s, &prov);
            }
            while let Some(t) = self.type_stack.pop() {
                let prov = self.type_prov[&t].clone();
                self.visit_type(t, &prov);
            }
            while let Some(c) = self.const_stack.pop() {
                let prov = self.const_prov[&c].clone();
                self.visit_const(c, &prov);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "mirrors reach.rs visit_expr")]
    fn visit_expr(&mut self, e: ExprId, prov: &Provenance) {
        let ast = self.ast;
        let n = *ast.exprs.get(e);
        self.mark_qual(n.ty(), prov.clone());

        self.kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut self.kids);
        for i in 0..self.kids.len() {
            let k = self.kids[i];
            self.mark_expr_new(k, prov.clone());
        }

        match n.kind() {
            ExprKind::PackIndexingExpr => {
                if let Some(a) = ExprId::from_raw(n.a()) {
                    self.mark_expr_new(a, prov.clone());
                }
                if let Some(b) = ExprId::from_raw(n.b()) {
                    self.mark_expr_new(b, prov.clone());
                }
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(src) = ast.exprs.opaque_source(e) {
                    self.mark_expr_new(src, prov.clone());
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, written) = ast.exprs.rewritten_written(e);
                for w in ast.lists.iter::<ExprId>(written) {
                    self.mark_expr_new(w, prov.clone());
                }
            }
            ExprKind::CoawaitExpr | ExprKind::CoyieldExpr => {
                for item in ast.lists.iter::<ExprId>(ListId::new(n.a())) {
                    self.mark_expr_new(item, prov.clone());
                }
            }
            ExprKind::StmtExpr => {
                self.mark_stmt_new(ast.exprs.stmt_expr_body(e), prov.clone());
            }
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                if let Some(b) = l.body {
                    self.mark_stmt_new(b, prov.clone());
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(rd) = ast.requires_of(e) {
                    for &req in ast.templates.requirements(rd) {
                        match req {
                            Requirement::Simple(x) | Requirement::Nested(x) => {
                                self.mark_expr_new(x, prov.clone());
                            }
                            Requirement::Type(t, _) => self.mark_qual(t, prov.clone()),
                            Requirement::Compound { expr, constraint, .. } => {
                                self.mark_expr_new(expr, prov.clone());
                                if let Some(c) = constraint {
                                    self.mark_expr_new(c, prov.clone());
                                }
                            }
                        }
                    }
                }
            }
            ExprKind::CXXDefaultArgExpr => {
                if let Some(x) = ast.default_arg_expr(e) {
                    self.mark_expr_new(x, prov.clone());
                }
                if let Some(x) = ast.exprs.default_arg_rewritten(e) {
                    self.mark_expr_new(x, prov.clone());
                }
                for u in ast.exprs.use_immediates(e) {
                    self.mark_expr_new(u.invocation, prov.clone());
                    self.mark_const_new(u.value, prov.clone());
                }
            }
            ExprKind::CXXDefaultInitExpr => {
                if let Some(x) = ast.default_init_expr(e) {
                    self.mark_expr_new(x, prov.clone());
                }
                if let Some(x) = ast.exprs.default_arg_rewritten(e) {
                    self.mark_expr_new(x, prov.clone());
                }
                for u in ast.exprs.use_immediates(e) {
                    self.mark_expr_new(u.invocation, prov.clone());
                    self.mark_const_new(u.value, prov.clone());
                }
            }
            ExprKind::InitListExpr => {
                if let Some(syn) = ast.exprs.syntactic_list(e) {
                    self.mark_expr_new(syn, prov.clone());
                }
            }
            ExprKind::CXXNewExpr => {
                self.mark_qual(ast.exprs.new_extra(e).allocated_ty, prov.clone());
            }
            ExprKind::CXXTypeidExpr | ExprKind::UnaryExprOrTypeTraitExpr
                if n.has(ExprFlags::ARG_IS_TYPE) =>
            {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.mark_qual(q, prov.clone());
                }
            }
            ExprKind::VAArgExpr | ExprKind::CXXPseudoDestructorExpr => {
                if let Some(q) = QualType::from_raw(n.b()) {
                    self.mark_qual(q, prov.clone());
                }
            }
            ExprKind::TypeTraitExpr => {
                for &raw in ast.lists.get(ListId::new(n.a())) {
                    if let Some(q) = QualType::from_raw(raw) {
                        self.mark_qual(q, prov.clone());
                    }
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                if let Some(q) = QualType::from_raw(n.a()) {
                    self.mark_qual(q, prov.clone());
                }
                if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                    && let Some(dim) = extra.dim
                {
                    self.mark_expr_new(dim, prov.clone());
                }
            }
            ExprKind::CXXReflectExpr => {
                if n.aux() != Reflectee::DEPENDENT_NAME_TAG {
                    self.mark_reflectee(ast.reflect_operand(e), prov);
                }
                if let Some(r) = ReflectionId::from_raw(n.b()) {
                    self.mark_reflection(r, prov);
                }
            }
            ExprKind::GenericSelectionExpr => {
                if let GenericControl::Type(t, _) = ast.exprs.generic_control(e, &ast.lists) {
                    self.mark_qual(t, prov.clone());
                }
                for assoc in ast.exprs.generic_assocs(e, &ast.lists) {
                    if let Some(t) = assoc.ty {
                        self.mark_qual(t, prov.clone());
                    }
                    self.mark_expr_new(assoc.expr, prov.clone());
                }
            }
            ExprKind::ConceptSpecializationExpr | ExprKind::SubstNonTypeTemplateParmPackExpr => {
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.mark_args(args, prov);
                }
            }
            ExprKind::DeclRefExpr => {
                if let Some(x) = ast.exprs.decl_ref_extra(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q, prov);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args, prov);
                    }
                }
            }
            ExprKind::MemberExpr => {
                if let Some(x) = ast.exprs.cold.member_extra.get(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q, prov);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args, prov);
                    }
                }
                if let Some(x) = ast.exprs.cold.member_overload.get(e) {
                    if let Some(q) = x.qualifier {
                        self.mark_nns(q, prov);
                    }
                    if let Some(args) = x.template_args {
                        self.mark_args(args, prov);
                    }
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.mark_nns(q, prov);
                }
            }
            ExprKind::ConstantExpr => {
                if let Some(v) = ast.exprs.constant_value(e) {
                    self.mark_const_new(v, prov.clone());
                }
            }
            ExprKind::SourceLocExpr => {
                if let Some(sl) = ast.exprs.cold.source_loc.get(e) {
                    self.mark_const_new(sl.file, prov.clone());
                    self.mark_const_new(sl.file_name, prov.clone());
                    self.mark_const_new(sl.function, prov.clone());
                    if let Some(loc) = sl.location {
                        self.mark_const_new(loc, prov.clone());
                    }
                }
            }
            _ => {}
        }

        if let Some(&t) = ast.exprs.cold.cast_written.get(e) {
            self.mark_qual(t, prov.clone());
        }
        if let Some(&t) = ast.exprs.cold.compound_literal_written.get(e) {
            self.mark_qual(t, prov.clone());
        }
        if let Some(&t) = ast.exprs.cold.dtor_written_type.get(e) {
            self.mark_qual(t, prov.clone());
        }
        if let Some(&t) = ast.exprs.cold.conv_written_type.get(e) {
            self.mark_qual(t, prov.clone());
        }
        if let Some((t, comps)) = ast.exprs.offsetof_pattern(e) {
            self.mark_qual(t, prov.clone());
            for comp in comps {
                if let OffsetofComponent::Index { index, .. } = *comp {
                    self.mark_expr_new(index, prov.clone());
                }
            }
        }
        if let Some(steps) = ast.exprs.offsetof_layout(e) {
            for step in steps {
                if let OffsetofStep::Index { index, .. } = *step {
                    self.mark_expr_new(index, prov.clone());
                }
            }
        }
        if let Some((t, _)) = ast.exprs.cold.offsetof_designator.get(e) {
            self.mark_qual(*t, prov.clone());
        }
        if let Some(&args) = ast.exprs.cold.splice_args.get(e) {
            self.mark_args(args, prov);
        }
        if let Some(&c) = ast.exprs.cold.default_imm.get(e) {
            self.mark_const_new(c, prov.clone());
        }
        if let Some(&args) = ast.templates.expr_targs.get(e) {
            self.mark_args(args, prov);
        }
        if let Some(&q) = ast.templates.expr_nns.get(e) {
            self.mark_nns(q, prov);
        }
        if let Some(&args) = ast.templates.size_of_pack_partial.get(e) {
            self.mark_args(args, prov);
        }
        if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
            self.mark_expr_new(orig, prov.clone());
        }
        if let Some(&w) = ast.templates.pack_index_written.get(e) {
            self.mark_expr_new(w, prov.clone());
        }
        if let Some(&(t, _)) = ast.templates.pseudo_dtor_first.get(e) {
            self.mark_qual(t, prov.clone());
        }
    }

    #[allow(clippy::too_many_lines, reason = "mirrors reach.rs visit_stmt")]
    fn visit_stmt(&mut self, s: StmtId, prov: &Provenance) {
        let ast = self.ast;
        let stmts = &ast.stmts;
        let lists = &ast.lists;
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                    self.mark_stmt_new(c, prov.clone());
                }
            }
            StmtKind::ExprStmt => self.mark_expr_new(stmts.expr_stmt_expr(s), prov.clone()),
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                if let Some(st) = i.init {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(e) = i.cond {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(st) = i.then {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(st) = i.els {
                    self.mark_stmt_new(st, prov.clone());
                }
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                if let Some(st) = w.init {
                    self.mark_stmt_new(st, prov.clone());
                }
                self.mark_expr_new(w.cond, prov.clone());
                self.mark_stmt_new(w.body, prov.clone());
            }
            StmtKind::CaseStmt => {
                let c = *stmts.case_data(s);
                self.mark_expr_new(c.lhs, prov.clone());
                if let Some(e) = c.rhs {
                    self.mark_expr_new(e, prov.clone());
                }
                self.mark_stmt_new(c.sub, prov.clone());
            }
            StmtKind::DefaultStmt => self.mark_stmt_new(stmts.default_sub(s), prov.clone()),
            StmtKind::LabelStmt => self.mark_stmt_new(stmts.sub_stmt(s), prov.clone()),
            StmtKind::AttributedStmt => {
                for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                    self.mark_attr(a, prov);
                }
                self.mark_stmt_new(stmts.sub_stmt(s), prov.clone());
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *stmts.loop_data(s);
                if let Some(st) = l.init {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(e) = l.cond {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = l.inc {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(st) = l.body {
                    self.mark_stmt_new(st, prov.clone());
                }
            }
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                if let Some(st) = r.init {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(e) = r.cond {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = r.inc {
                    self.mark_expr_new(e, prov.clone());
                }
                self.mark_stmt_new(r.body, prov.clone());
            }
            StmtKind::CXXExpansionStmt => {
                let x = *stmts.expansion_data(s);
                if let Some(st) = x.init {
                    self.mark_stmt_new(st, prov.clone());
                }
                for e in lists.iter::<ExprId>(x.exprs) {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = x.range_init {
                    self.mark_expr_new(e, prov.clone());
                }
                self.mark_stmt_new(x.body, prov.clone());
                for st in lists.iter::<StmtId>(x.prelude) {
                    self.mark_stmt_new(st, prov.clone());
                }
                for st in lists.iter::<StmtId>(x.expansions) {
                    self.mark_stmt_new(st, prov.clone());
                }
                for e in lists.iter::<ExprId>(x.count) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = stmts.return_value(s) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            StmtKind::IndirectGotoStmt => {
                self.mark_expr_new(stmts.indirect_goto_target(s), prov.clone());
            }
            StmtKind::ContractAssertStmt => {
                self.mark_expr_new(stmts.contract_cond(s), prov.clone());
            }
            StmtKind::CoreturnStmt => {
                if let Some(e) = stmts.coreturn_operand(s) {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = stmts.coreturn_promise_call(s) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            StmtKind::CoroutineBodyStmt => {
                let c = *stmts.coroutine_body(s);
                self.mark_stmt_new(c.body, prov.clone());
                self.mark_stmt_new(c.promise_stmt, prov.clone());
                self.mark_expr_new(c.init_suspend, prov.clone());
                self.mark_expr_new(c.final_suspend, prov.clone());
                if let Some(st) = c.on_exception {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(st) = c.on_fallthrough {
                    self.mark_stmt_new(st, prov.clone());
                }
                self.mark_expr_new(c.allocate, prov.clone());
                self.mark_expr_new(c.deallocate, prov.clone());
                self.mark_expr_new(c.return_value, prov.clone());
                if let Some(st) = c.return_stmt {
                    self.mark_stmt_new(st, prov.clone());
                }
                if let Some(st) = c.return_on_alloc_failure {
                    self.mark_stmt_new(st, prov.clone());
                }
                for m in lists.iter::<StmtId>(c.param_moves) {
                    self.mark_stmt_new(m, prov.clone());
                }
            }
            StmtKind::GCCAsmStmt => {
                for op in stmts.asm_operands(s) {
                    self.mark_expr_new(op.expr, prov.clone());
                }
            }
            StmtKind::CXXTryStmt => {
                self.mark_stmt_new(stmts.try_block(s), prov.clone());
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    self.mark_stmt_new(h, prov.clone());
                }
            }
            StmtKind::CXXCatchStmt => self.mark_stmt_new(stmts.catch_block(s), prov.clone()),
            StmtKind::DeclStmt
            | StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "mirrors reach.rs visit_type")]
    fn visit_type(&mut self, t: TypeId, prov: &Provenance) {
        let types = &self.ast.types;
        if matches!(
            types.view(t),
            TypeView::Function(p) if !matches!(types.exc_spec(&p), ExcSpec::None)
        ) && types.without_exc_sugar(QualType::unqual(t)) != QualType::unqual(t)
            && let Some(&proto) = types.proto(QualType::unqual(t))
        {
            self.mark_func_proto(t, &proto, prov);
        }
        if let Some(args) = types.arg_origin(t) {
            self.mark_args(args, prov);
        }
        if let Some(c) = types.alias_converted_entry(t) {
            self.mark_args(c.args, prov);
        }
        let mark_operand = |r: &mut Self, o: ExprOperand| match o {
            ExprOperand::Expr(e) => r.mark_expr_new(e, prov.clone()),
            ExprOperand::Profile(p) => {
                if let Some(e) = r.ast.types.expr_origin(t, p) {
                    r.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = r.ast.types.profile_expr(p) {
                    r.mark_expr_new(e, prov.clone());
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
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::InjectedClassName { injected: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. } => {
                self.mark_qual(x, prov.clone());
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.mark_qual(elem, prov.clone());
                if let Some(e) = size_expr {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            TypeView::QualifiedArray { base, .. } => self.mark_type_new(base, prov.clone()),
            TypeView::MemberPointer { pointee, class } => {
                self.mark_qual(pointee, prov.clone());
                self.mark_type_new(class, prov.clone());
            }
            TypeView::ConstantArray(a) => {
                self.mark_qual(a.elem, prov.clone());
                if let Some(e) = a.size_expr {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.mark_qual(elem, prov.clone());
                self.mark_expr_new(size, prov.clone());
            }
            TypeView::DependentBitInt { width, .. } => mark_operand(self, width),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.mark_qual(elem, prov.clone());
                mark_operand(self, size);
            }
            TypeView::Function(p) => self.mark_func_proto(t, &p, prov),
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.mark_nns(n, prov);
                }
                self.mark_qual(named, prov.clone());
            }
            TypeView::DependentName { nns, .. } => self.mark_nns(nns, prov),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.mark_nns(nns, prov);
                self.mark_args(args, prov);
            }
            TypeView::TemplateSpecialization { args, underlying, .. } => {
                self.mark_args(args, prov);
                if let Some(u) = underlying {
                    self.mark_qual(u, prov.clone());
                }
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => self.mark_args(pack, prov),
            TypeView::PackIndexing { pattern, index, selected } => {
                self.mark_qual(pattern, prov.clone());
                mark_operand(self, index);
                if let Some(r) = selected {
                    self.mark_qual(r, prov.clone());
                }
            }
            TypeView::Decltype { expr, underlying } => {
                self.mark_expr_new(expr, prov.clone());
                self.mark_qual(underlying, prov.clone());
            }
            TypeView::DependentDecltype(p) => {
                if let Some(e) = types.expr_origin(t, p) {
                    self.mark_expr_new(e, prov.clone());
                }
                if let Some(e) = types.profile_expr(p) {
                    self.mark_expr_new(e, prov.clone());
                }
            }
            TypeView::TypeOf { operand, underlying, .. } => {
                match operand {
                    TypeOfOperand::Expr(e) => self.mark_expr_new(e, prov.clone()),
                    TypeOfOperand::Type(ty) => self.mark_qual(ty, prov.clone()),
                    TypeOfOperand::Profile(p) => {
                        if let Some(e) = types.profile_expr(p) {
                            self.mark_expr_new(e, prov.clone());
                        }
                    }
                }
                if let Some(u) = underlying {
                    self.mark_qual(u, prov.clone());
                }
            }
            TypeView::UnaryTransform { base, result, .. } => {
                self.mark_qual(base, prov.clone());
                if let Some(u) = result {
                    self.mark_qual(u, prov.clone());
                }
            }
            TypeView::Auto { deduced, args, .. } => {
                if let Some(d) = deduced {
                    self.mark_qual(d, prov.clone());
                }
                if let Some(a) = args {
                    self.mark_args(a, prov);
                }
            }
            TypeView::DeducedTemplateSpecialization { deduced, .. } => {
                if let Some(d) = deduced {
                    self.mark_qual(d, prov.clone());
                }
            }
            TypeView::Attributed { modified, equivalent, .. } => {
                self.mark_qual(modified, prov.clone());
                self.mark_qual(equivalent, prov.clone());
            }
            TypeView::Decayed { original, adjusted } => {
                self.mark_qual(original, prov.clone());
                self.mark_qual(adjusted, prov.clone());
            }
            TypeView::Splice { operand, designated } => {
                mark_operand(self, operand);
                if let Some(u) = designated {
                    self.mark_qual(u, prov.clone());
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

    fn visit_const(&mut self, c: ConstValueId, prov: &Provenance) {
        let mark_base = |r: &mut Self, base: PtrBase| match base {
            PtrBase::StringLit { origin, .. } | PtrBase::Label { origin, .. } => {
                r.mark_expr_new(origin, prov.clone());
            }
            PtrBase::LabelDiff { plus, minus, .. } => {
                r.mark_expr_new(plus, prov.clone());
                r.mark_expr_new(minus, prov.clone());
            }
            PtrBase::Const(inner) => r.mark_const_new(inner, prov.clone()),
            PtrBase::TypeInfo(ty) => r.mark_qual(ty, prov.clone()),
            PtrBase::Decl(_) | PtrBase::Function(_) | PtrBase::Temporary(_) | PtrBase::Absolute => {
            }
        };
        match self.ast.consts.get(c) {
            ConstValue::Scalar(s) => match s {
                Scalar::Pointer { ty, base, designated, .. } => {
                    self.mark_qual(ty, prov.clone());
                    mark_base(self, base);
                    if let Some(d) = designated {
                        self.mark_qual(d, prov.clone());
                    }
                }
                Scalar::Reflection { ty, id, .. } => {
                    self.mark_qual(ty, prov.clone());
                    self.mark_reflection(id, prov);
                }
                Scalar::Int { ty, .. }
                | Scalar::Bool { ty, .. }
                | Scalar::Float { ty, .. }
                | Scalar::Null { ty, .. }
                | Scalar::MemberPtr { ty, .. } => self.mark_qual(ty, prov.clone()),
            },
            ConstValue::Aggregate(img) => {
                self.mark_qual(img.ty, prov.clone());
                for rel in img.relocs {
                    self.mark_const_new(rel.value, prov.clone());
                }
            }
        }
    }
}

fn is_error_type(ast: &Ast, t: TypeId) -> bool {
    ast.types.is_error(QualType::unqual(t))
        || matches!(ast.types.view(t), TypeView::Invalid | TypeView::Builtin(BuiltinType::Error))
}

fn describe_decl(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    let n = ast.decls.get(d);
    let name = n
        .name()
        .as_ident()
        .map_or_else(|| format!("{:?}", n.name()), |s| ast.symbols().as_str(s).to_owned());
    let loc =
        sm.line_col(n.loc()).map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
    format!(
        "d{} {:?} {:?} @{loc} invalid={} subst_failed={:?} ctx={:?} closure_owner={:?}",
        d.raw(),
        n.kind(),
        name,
        n.has(DeclFlags::INVALID),
        ast.decls.subst_failed(d),
        n.ctx(),
        ast.closure_owner(d)
    )
}

fn describe_expr(ast: &Ast, sm: &SourceManager, e: ExprId) -> String {
    let n = ast.exprs.get(e);
    let loc =
        sm.line_col(n.loc()).map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
    format!(
        "e{} {:?} deps={:?} ty={:?} @{loc}",
        e.raw(),
        n.kind(),
        n.deps(),
        ast.types.view(n.ty().ty())
    )
}

fn collect_arg_exprs(ast: &Ast, args: ArgListId, out: &mut Vec<ExprId>) {
    let mut stack = vec![args];
    while let Some(l) = stack.pop() {
        for &a in ast.types.args(l) {
            match a.view() {
                ArgView::Pack(inner) => stack.push(inner),
                ArgView::Expr { expr, profile } => {
                    out.push(expr);
                    if let Some(p) = profile
                        && let Some(e) = ast.types.profile_expr(p)
                    {
                        out.push(e);
                    }
                }
                ArgView::Profile(p) => {
                    if let Some(e) = ast.types.profile_expr(p) {
                        out.push(e);
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Debug, Default)]
struct AuditReport {
    total_error_exprs: usize,
    total_recovery_exprs: usize,
    recovery_expr_locs: Vec<(u32, u32)>,
    reachable_error_exprs: Vec<String>,
    /// Error types reached from unfiltered `ast.decls.ids()` (must all originate
    /// in `is_failed_subst_decl`).
    reachable_error_types_unfiltered_non_failed: Vec<String>,
    reachable_error_types_via_failed: usize,
    /// Error types reached when skipping `is_failed_subst_decl`.
    reachable_error_types_filtered: Vec<String>,
    /// Side-table hits outside `pattern_nodes()`.
    side_table_hits: Vec<String>,
    /// `pattern_nodes()` entries naming an `ExprDeps::ERROR` expression or error type.
    pattern_node_error_hits: Vec<String>,
}

#[allow(clippy::too_many_lines, reason = "checks reachability and every side table in one pass")]
fn audit_ast(ast: &Ast, sm: &SourceManager) -> AuditReport {
    let mut rep = AuditReport::default();

    let mut error_exprs = BTreeSet::new();
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(i as u32);
        let n = ast.exprs.get(e);
        if n.kind() == ExprKind::RecoveryExpr {
            rep.total_recovery_exprs += 1;
            if let Some(lc) = sm.line_col(n.loc()) {
                rep.recovery_expr_locs.push((lc.line, lc.col));
            }
        }
        if n.deps().contains(ExprDeps::ERROR) || n.kind() == ExprKind::RecoveryExpr {
            rep.total_error_exprs += 1;
            error_exprs.insert(e);
        }
    }

    // Rule (i): Ast::reachable_exprs() & Ast::unreachable_exprs()
    let official_reach = ast.reachable_exprs();
    let unreachable_set: HashSet<ExprId> = ast.unreachable_exprs().into_iter().collect();
    let mut walk_all = AuditWalk::new(ast, false);
    walk_all.seed_roots();
    walk_all.drain();

    // Parity check: AuditWalk must reach the exact same expression set as
    // `Ast::reachable_exprs()` in both directions, so adding a root to
    // `reach.rs` without updating `AuditWalk` fails immediately.
    let mut mirror_only = Vec::new();
    let mut official_only = Vec::new();
    for (i, &in_official) in official_reach.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
        let e = ExprId::new(i as u32);
        let in_mirror = walk_all.expr_prov.contains_key(&e);
        if in_mirror && !in_official {
            mirror_only.push(describe_expr(ast, sm, e));
        } else if in_official && !in_mirror {
            official_only.push(describe_expr(ast, sm, e));
        }
    }
    assert_eq!(
        (mirror_only.len(), official_only.len()),
        (0, 0),
        "AuditWalk drifted from Ast::reachable_exprs():\n  mirror_only={mirror_only:?}\n  official_only={official_only:?}"
    );

    for &e in &error_exprs {
        let is_reach = official_reach[e.index() as usize];
        assert_eq!(
            !is_reach,
            unreachable_set.contains(&e),
            "unreachable_exprs() must be the exact complement of reachable_exprs()"
        );
        if is_reach {
            let prov_str = match walk_all.expr_prov.get(&e) {
                Some(prov) => {
                    let root = prov
                        .root_decl
                        .map_or_else(|| "<global>".to_owned(), |d| describe_decl(ast, sm, d));
                    format!("via {} from {root}", prov.via)
                }
                None => "<reached by official reachable_exprs>".to_owned(),
            };
            rep.reachable_error_exprs.push(format!("{} <-- {prov_str}", describe_expr(ast, sm, e)));
        }
    }

    // Rule (ii): Error types reachable ONLY through `is_rule2_error_type_root`
    // (`ast.in_failed_substitution(d) || ast.decls.subst_failed(d) == Some(OtherTrapped)`).
    for (&t, prov) in &walk_all.type_prov {
        if is_error_type(ast, t) {
            let via_failed = prov.root_decl.is_some_and(|d| is_rule2_error_type_root(ast, d));
            if via_failed {
                rep.reachable_error_types_via_failed += 1;
            } else {
                let root = prov
                    .root_decl
                    .map_or_else(|| "<global>".to_owned(), |d| describe_decl(ast, sm, d));
                rep.reachable_error_types_unfiltered_non_failed.push(format!(
                    "t{} {:?} <-- via {} from {root}",
                    t.raw(),
                    ast.types.view(t),
                    prov.via
                ));
            }
        }
    }

    let mut walk_filtered = AuditWalk::new(ast, true);
    walk_filtered.seed_roots();
    walk_filtered.drain();
    for (&t, prov) in &walk_filtered.type_prov {
        if is_error_type(ast, t) {
            let root =
                prov.root_decl.map_or_else(|| "<global>".to_owned(), |d| describe_decl(ast, sm, d));
            rep.reachable_error_types_filtered.push(format!(
                "t{} {:?} <-- via {} from {root}",
                t.raw(),
                ast.types.view(t),
                prov.via
            ));
        }
    }

    // Side tables: written-reference rows, token-less selections, pending maps,
    // pattern nodes, substitution keys/roots/deduction inputs, odr-use records, constants.
    let wr = &ast.written_refs;
    for sel in wr.token_less_selections() {
        if let TokenLessCause::Expr(e) = sel.cause
            && error_exprs.contains(&e)
        {
            rep.side_table_hits.push(format!(
                "token_less_selection {:?} references {}",
                sel.role,
                describe_expr(ast, sm, e)
            ));
        }
    }
    for &e in &error_exprs {
        if let Some(w) = wr.pending_for(e) {
            rep.side_table_hits.push(format!(
                "written_refs.pending_for({w:?}) references {}",
                describe_expr(ast, sm, e)
            ));
        }
        if let Some((w, _)) = wr.spec_pending_for(e) {
            rep.side_table_hits.push(format!(
                "written_refs.spec_pending_for({w:?}) references {}",
                describe_expr(ast, sm, e)
            ));
        }
        if let Some((w, _)) = wr.subst_pending_of(e) {
            rep.side_table_hits.push(format!(
                "written_refs.subst_pending_of({w:?}) references {}",
                describe_expr(ast, sm, e)
            ));
        }
    }
    for (node, wid) in wr.pattern_nodes() {
        match node {
            PatternNode::Expr(e)
            | PatternNode::Oper(e, _)
            | PatternNode::ExprType(e)
            | PatternNode::ExprRow(e)
                if error_exprs.contains(&e) =>
            {
                rep.pattern_node_error_hits.push(format!(
                    "pattern_node {node:?} ({wid:?}) references {}",
                    describe_expr(ast, sm, e)
                ));
            }
            PatternNode::Type(q, _) if is_error_type(ast, q.ty()) => {
                rep.pattern_node_error_hits
                    .push(format!("pattern_node {node:?} ({wid:?}) has error type"));
            }
            _ => {}
        }
    }
    for (kid, key) in wr.subst_keys() {
        let mut arg_exprs = Vec::new();
        collect_arg_exprs(ast, key.args, &mut arg_exprs);
        if let Some(d) = key.deduced() {
            collect_arg_exprs(ast, d, &mut arg_exprs);
        }
        for e in arg_exprs {
            if error_exprs.contains(&e) {
                rep.side_table_hits.push(format!(
                    "subst_key {kid:?} ({:?}) args references {}",
                    key.kind,
                    describe_expr(ast, sm, e)
                ));
            }
        }
        for slot in wr.subst_root(kid) {
            if let Some(e) = slot.as_expr()
                && error_exprs.contains(&e)
            {
                rep.side_table_hits.push(format!(
                    "subst_root {kid:?} ({:?}) references {}",
                    key.kind,
                    describe_expr(ast, sm, e)
                ));
            }
            if let Some(q) = slot.as_type()
                && is_error_type(ast, q.ty())
            {
                rep.side_table_hits
                    .push(format!("subst_root {kid:?} ({:?}) has error type", key.kind));
            }
            if let Some(args) = slot.as_args() {
                let mut slot_exprs = Vec::new();
                collect_arg_exprs(ast, args, &mut slot_exprs);
                for e in slot_exprs {
                    if error_exprs.contains(&e) {
                        rep.side_table_hits.push(format!(
                            "subst_root {kid:?} ({:?}) args references {}",
                            key.kind,
                            describe_expr(ast, sm, e)
                        ));
                    }
                }
            }
        }
    }
    for (dinp_id, dinp) in wr.subst_deduction_inputs() {
        for p in wr.subst_deduction_input_params(dinp) {
            for &e in wr.subst_deduction_param_operands(p) {
                if error_exprs.contains(&e) {
                    rep.side_table_hits.push(format!(
                        "subst_deduction_input {dinp_id:?} references {}",
                        describe_expr(ast, sm, e)
                    ));
                }
            }
        }
    }
    if ast.odr_uses.is_on() {
        for (d, _) in ast.decls.subst_failed_decls() {
            if ast.odr_use(d).is_some_and(|u| u.state == OdrUseState::Used) {
                rep.side_table_hits.push(format!(
                    "odr_use reports Used on failed decl {}",
                    describe_decl(ast, sm, d)
                ));
            }
        }
    }
    for c in ast.consts.ids() {
        let ty = ast.consts.ty(c);
        if is_error_type(ast, ty.ty()) {
            rep.side_table_hits.push(format!("const {c:?} has error type"));
        }
        if let ConstValue::Scalar(Scalar::Pointer { base, designated, .. }) = ast.consts.get(c) {
            match base {
                PtrBase::StringLit { origin, .. } | PtrBase::Label { origin, .. }
                    if error_exprs.contains(&origin) =>
                {
                    rep.side_table_hits.push(format!(
                        "const {c:?} base references {}",
                        describe_expr(ast, sm, origin)
                    ));
                }
                PtrBase::LabelDiff { plus, minus, .. } => {
                    if error_exprs.contains(&plus) {
                        rep.side_table_hits.push(format!(
                            "const {c:?} plus references {}",
                            describe_expr(ast, sm, plus)
                        ));
                    }
                    if error_exprs.contains(&minus) {
                        rep.side_table_hits.push(format!(
                            "const {c:?} minus references {}",
                            describe_expr(ast, sm, minus)
                        ));
                    }
                }
                PtrBase::TypeInfo(q) if is_error_type(ast, q.ty()) => {
                    rep.side_table_hits.push(format!("const {c:?} TypeInfo has error type"));
                }
                _ => {}
            }
            if let Some(d) = designated
                && is_error_type(ast, d.ty())
            {
                rep.side_table_hits.push(format!("const {c:?} designated has error type"));
            }
        }
    }

    rep
}

#[track_caller]
fn assert_contract_clean(label: &str, rep: &AuditReport) {
    assert!(
        rep.reachable_error_exprs.is_empty(),
        "{label}: reachable ExprDeps::ERROR expression(s) in error-free unit: {:?}",
        rep.reachable_error_exprs
    );
    assert!(
        rep.reachable_error_types_unfiltered_non_failed.is_empty(),
        "{label}: error type(s) reachable outside failed-subst decls: {:?}",
        rep.reachable_error_types_unfiltered_non_failed
    );
    assert!(
        rep.reachable_error_types_filtered.is_empty(),
        "{label}: error type(s) reachable after skipping failed-subst decls: {:?}",
        rep.reachable_error_types_filtered
    );
    assert!(
        rep.side_table_hits.is_empty(),
        "{label}: side table(s) reference error expr/type: {:?}",
        rep.side_table_hits
    );
    assert!(
        rep.pattern_node_error_hits.is_empty(),
        "{label}: pattern_nodes() references error expr/type: {:?}",
        rep.pattern_node_error_hits
    );
}

fn compile_and_audit(
    label: &str,
    src: &str,
    extra_args: &[&str],
    ext: &str,
    keys: bool,
) -> (u32, UnitEnd, AuditReport, Option<String>) {
    let dir = scratch(label);
    let file = dir.join(format!("t.{ext}"));
    std::fs::write(&file, src).unwrap();
    let mut cl: Vec<String> = vec!["-fsyntax-only".to_owned()];
    for &a in extra_args {
        cl.push(a.to_owned());
    }
    cl.push(file.to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    opts.odr_uses = true;
    let argv0 = if ext == "c" { "kiln" } else { "kiln++" };
    let r = run_front_end(argv0, &cl, opts, |fe| audit_ast(fe.ast, fe.sm)).unwrap();
    let first_err = r.first_error.as_ref().map(|e| format!("{e:?}"));
    (r.errors, r.unit_end, r.value.unwrap_or_default(), first_err)
}

#[track_caller]
fn check_clean_both_key_modes(
    label: &str,
    src: &str,
    extra_args: &[&str],
    ext: &str,
    min_recovery_exprs: usize,
) -> AuditReport {
    let mut last = AuditReport::default();
    for keys in [false, true] {
        let tag = format!("{label}[keys={keys}]");
        let (errs, end, rep, first_err) = compile_and_audit(label, src, extra_args, ext, keys);
        assert_eq!(errs, 0, "{tag}: expected 0 errors, got {errs}: {first_err:?}");
        assert_eq!(end, UnitEnd::Complete, "{tag}: expected complete unit");
        assert!(
            rep.total_recovery_exprs >= min_recovery_exprs,
            "{tag}: expected at least {min_recovery_exprs} RecoveryExpr(s) in raw arena, got {}",
            rep.total_recovery_exprs
        );
        assert_contract_clean(&tag, &rep);
        last = rep;
    }
    last
}

const TARGET_AARCH64: &[&str] = &["-std=c++20", "--target=aarch64-unknown-linux-gnu"];

#[test]
fn core_contract_r1_r2_r3_and_positive_control() {
    // R1: SFINAE trailing return type with variadic fallback.
    let r1 = check_clean_both_key_modes(
        "r1_end_ellipsis",
        "template<class T> auto end(T &x) -> decltype(x.end());\n\
         void end(...);\n\
         void test() { int a; end(a); }\n",
        TARGET_AARCH64,
        "cpp",
        1,
    );
    assert!(
        r1.recovery_expr_locs.iter().any(|&(line, col)| line == 1 && col >= 46),
        "R1: expected RecoveryExpr at substituted member name on line 1, got {:?}",
        r1.recovery_expr_locs
    );
    assert!(r1.reachable_error_types_via_failed >= 1, "R1: failed spec carries ERROR type");

    // R2: SFINAE trailing return type with array overload fallback.
    let r2 = check_clean_both_key_modes(
        "r2_end_array",
        "template<class T> auto end(T &x) -> decltype(x.end());\n\
         template<class T> T *end(T (&x)[2]) { return x + 2; }\n\
         void test() { int a[2]; (void)end(a); }\n",
        TARGET_AARCH64,
        "cpp",
        1,
    );
    assert!(r2.reachable_error_types_via_failed >= 1, "R2: failed spec carries ERROR type");

    // R3-equivalent (self-contained, no standard headers): failing traits + array end.
    check_clean_both_key_modes(
        "r3_equiv",
        "static_assert(!__is_constructible(int, int*));\n\
         static_assert(!__is_convertible(int*, int));\n\
         template<class T> auto my_end(T &x) -> decltype(x.end());\n\
         template<class T, unsigned long N> T *my_end(T (&x)[N]) { return x + N; }\n\
         int *f(int (&a)[4]) { return my_end(a); }\n",
        TARGET_AARCH64,
        "cpp",
        3,
    );

    // Positive control: a unit with a real error has errors >= 1 and at least one
    // reachable RecoveryExpr / ExprDeps::ERROR expression.
    for keys in [false, true] {
        let (errs, end, rep, _) = compile_and_audit(
            "positive_control",
            "int bad() { return undefined_var + 1; }\n",
            TARGET_AARCH64,
            "cpp",
            keys,
        );
        assert!(errs >= 1, "positive control must report at least one error");
        assert_eq!(end, UnitEnd::Complete);
        assert!(
            !rep.reachable_error_exprs.is_empty(),
            "positive control must have at least one reachable RecoveryExpr/ExprDeps::ERROR"
        );
    }
}

#[test]
fn real_libstdcxx_iterator_and_type_traits() {
    let dir = scratch("libstdcxx_probe");
    let probe = dir.join("probe.cpp");
    std::fs::write(&probe, "#include <iterator>\n#include <type_traits>\n").unwrap();
    let probe_cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", "-stdlib=libstdc++", probe.to_str().unwrap()]
            .into_iter()
            .map(str::to_owned)
            .collect();
    let probe_res = run_front_end("kiln++", &probe_cl, FrontEndOptions::default(), |_| ()).unwrap();
    if probe_res.errors > 0 || probe_res.unit_end != UnitEnd::Complete {
        let missing_header = probe_res.first_error.as_ref().is_some_and(|e| {
            e.id == Some(kiln_diag::DiagId::pp_file_not_found)
                && e.message.contains("file not found")
                && (e.message.contains("'iterator'") || e.message.contains("'type_traits'"))
        });
        if missing_header && std::env::var_os("CI").is_none() {
            let test = "real_libstdcxx_iterator_and_type_traits";
            toolchain::missing(toolchain::REQUIRE_GCC, test, "no libstdc++ headers on this host");
            return;
        }
        panic!(
            "libstdc++ <iterator>/<type_traits> probe failed (errors={}, unit_end={:?}, CI={:?}): {:?}",
            probe_res.errors,
            probe_res.unit_end,
            std::env::var_os("CI"),
            probe_res.first_error
        );
    }

    let src = "#include <iterator>\n\
               #include <type_traits>\n\
               static_assert(!std::is_constructible_v<int, int*>);\n\
               static_assert(!std::is_convertible_v<int*, int>);\n\
               int *use_end(int (&a)[2]) { return std::end(a); }\n";
    let rep = check_clean_both_key_modes(
        "r3_real_libstdcxx",
        src,
        &["-std=c++20", "-stdlib=libstdc++"],
        "cpp",
        1,
    );
    assert!(rep.reachable_error_types_via_failed >= 1);
}

#[test]
#[allow(clippy::too_many_lines, reason = "table of root-set trial cases plus membership check")]
fn root_set_abandoned_trial_declarations() {
    let cases: &[(&str, &str, usize)] = &[
        (
            "abandoned_spec_params",
            "template<class T> auto f(T x, decltype(x.nope()) y = 0) -> int;\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n",
            1,
        ),
        (
            "lambda_sig_in_failed_deduction",
            "template<class T> auto f(T x) -> decltype([](T y) -> decltype(y.nope()) { return 0; }(x));\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n",
            1,
        ),
        (
            "lambda_param_in_failed_deduction",
            "template<class T> auto f(T x) -> decltype([](decltype(T::nope())) { return 0; });\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n",
            0,
        ),
        (
            "generic_lambda_sig_in_failed_deduction",
            "template<class T> auto f(T x) -> decltype([](auto a) -> decltype(a.nope()) { return 0; }(x));\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n",
            2,
        ),
        (
            "lambda_created_before_sfinae_fail",
            "template<class T> auto f(T x) -> decltype([](T a) { return a; }(x), x.nope());\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n",
            1,
        ),
        (
            "stmt_expr_local_in_requires_and_generic_lambda",
            "template<class T> constexpr bool probe_var() {\n\
               return requires(T x) { ({ int v = x.nope(); v; }); };\n\
             }\n\
             template<class T> constexpr bool probe_auto_var() {\n\
               return requires(T x) { ({ auto v = x.nope(); v; }); };\n\
             }\n\
             template<class L> constexpr bool callable = requires(L l) { l(1); };\n\
             void g() {\n\
               auto l = [](auto t) -> decltype(({ int x = t.foo(); x; })) { return 0; };\n\
               static_assert(!callable<decltype(l)>);\n\
             }\n\
             static_assert(!probe_var<int>());\n\
             static_assert(!probe_auto_var<int>());\n",
            6,
        ),
        (
            "trapped_narrowing_keeps_signature",
            "template<class T> auto h(T t) -> decltype(int{t});\n\
             long h(...);\n\
             long u() { return h(1.5); }\n",
            0,
        ),
        (
            "failed_default_arg_and_requires_params",
            "template<class T> auto f(T x, int y = T::nope()) -> decltype(T::also_nope());\n\
             void f(...);\n\
             void g() { int a = 0; f(a); }\n\
             template<class T> concept BadParam = requires(decltype(T::nope()) x) { x; };\n\
             template<class T> concept BadParam2 = requires(T x, decltype(x.nope()) y) { y; };\n\
             static_assert(!BadParam<int>);\n\
             static_assert(!BadParam2<int>);\n",
            1,
        ),
    ];

    for &(label, src, min_rec) in cases {
        check_clean_both_key_modes(label, src, TARGET_AARCH64, "cpp", min_rec);
    }

    // Explicitly pin root-set membership facts:
    // failed FunctionSignature specializations remain in `specs_of`, and
    // LocalOfFailedSignature closure records remain in `members(ctx)` with
    // `closure_owner` pointing to the failed specialization.
    let dir = scratch("root_set_membership");
    let file = dir.join("t.cpp");
    std::fs::write(
        &file,
        "template<class T> auto f(T x) -> decltype([](T y) -> decltype(y.nope()) { return 0; }(x));\n\
         void f(...);\n\
         void g() { int a = 0; f(a); }\n",
    )
    .unwrap();
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        "--target=aarch64-unknown-linux-gnu",
        file.to_str().unwrap(),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let failed = ast.decls.subst_failed_decls();
        let fn_spec = failed
            .iter()
            .find(|&&(_, k)| k == SubstFailedKind::FunctionSignature)
            .map(|&(d, _)| d)
            .expect("expected failed FunctionSignature specialization");
        let closure = failed
            .iter()
            .find(|&&(_, k)| k == SubstFailedKind::LocalOfFailedSignature)
            .map(|&(d, _)| d)
            .expect("expected LocalOfFailedSignature closure record");
        assert!(ast.in_failed_substitution(fn_spec));
        assert!(ast.in_failed_substitution(closure));
        let (_, si) = ast.spec_info(fn_spec).expect("spec_info");
        assert!(
            ast.templates.specs_of(si.template).contains(&fn_spec),
            "failed FunctionSignature spec stays in specs_of"
        );
        assert_eq!(ast.closure_owner(closure), Some(fn_spec));
        let ctx = ast.decls.get(closure).ctx().expect("closure ctx");
        assert!(
            ast.decls.members(ctx).any(|m| m == closure),
            "failed-signature closure stays in ctx members"
        );
        assert_eq!(ast.decls.get(fn_spec).ty(), Some(QualType::ERROR));
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

#[test]
#[allow(clippy::too_many_lines, reason = "covers positives, negatives, PCH, and module carry")]
fn in_failed_substitution_positives_negatives_and_carry() {
    // Exercise positives and negatives on one pattern that has BOTH a failing
    // specialization (`probe(int)`) and a succeeding sibling specialization
    // (`probe(Good)`):
    // - failed specialization + its parameter (`p_param`)
    // - closure class + call operator + capture field + operator param (2 levels down)
    // - local class `Loc` (2 levels down) and its field `fld` / method `get` (3 levels down)
    // - lambda inside a default argument of a failed signature
    // - negatives: pattern, pattern's closures/locals, successful sibling specialization
    //   and its closures/locals.
    let src = "\
struct Good { int nope() const { return 1; } };

template<class T>
auto probe(T p_param, int def_arg = [](T d_arg) { return 0; }(T{}))
    -> decltype(
        [p_param](int lam_param) {
            struct Loc {
                int fld;
                int get() const { return fld; }
            };
            return Loc{lam_param}.get();
        }(0),
        p_param.nope()
    );

int probe(...) { return -1; }

int run() {
    int a = 0;
    Good g{};
    return probe(a) + probe(g);
}
";
    let dir = scratch("in_failed_subst");
    let file = dir.join("t.cpp");
    std::fs::write(&file, src).unwrap();
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        "--target=aarch64-unknown-linux-gnu",
        file.to_str().unwrap(),
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let check_ast = |ast: &Ast, tag: &str| {
        let name_of = |d: DeclId| -> Option<&str> {
            ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s))
        };
        let failed_specs: Vec<DeclId> = ast
            .decls
            .subst_failed_decls()
            .into_iter()
            .filter(|&(d, k)| {
                k == SubstFailedKind::FunctionSignature && name_of(d) == Some("probe")
            })
            .map(|(d, _)| d)
            .collect();
        assert_eq!(failed_specs.len(), 1, "{tag}: expected 1 failed probe spec");
        let failed_spec = failed_specs[0];

        let ft = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate && name_of(d) == Some("probe")
            })
            .expect("probe template");
        let pattern = ast.template_info(ft).unwrap().pattern.expect("pattern");
        let ok_spec = ast
            .templates
            .specs_of(ft)
            .iter()
            .copied()
            .find(|&s| s != failed_spec)
            .expect("expected successful sibling probe<Good>");

        // Positives: failed specialization itself.
        assert!(ast.in_failed_substitution(failed_spec), "{tag}: failed_spec");

        // Failed specialization's parameter (`p_param` owned by failed_spec).
        let failed_params: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::ParmVar
                    && name_of(d) == Some("p_param")
                    && ast.decls.get(d).ctx() == Some(failed_spec)
            })
            .collect();
        assert_eq!(failed_params.len(), 1, "{tag}: expected failed_spec's p_param");
        assert!(ast.in_failed_substitution(failed_params[0]), "{tag}: failed_spec param");

        // Closures owned by failed_spec (both the main lambda with capture + local class
        // AND the default-argument lambda if instantiated during signature subst).
        let failed_closures: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord
                    && ast.closure_owner(d) == Some(failed_spec)
            })
            .collect();
        assert!(!failed_closures.is_empty(), "{tag}: expected closure(s) owned by failed_spec");
        let mut saw_call_op = false;
        let mut saw_capture_field = false;
        let mut saw_two_level_param = false;
        let mut saw_local_class = false;
        let mut saw_local_field = false;
        let mut saw_local_method = false;
        for &c in &failed_closures {
            assert!(ast.in_failed_substitution(c), "{tag}: failed closure {c:?}");
            for m in ast.decls.members(c) {
                let mk = ast.decls.get(m).kind();
                if mk == DeclKind::CXXMethod && ast.decls.get(m).name().as_operator().is_some() {
                    saw_call_op = true;
                    assert!(ast.in_failed_substitution(m), "{tag}: failed closure operator()");
                    // Two levels down: operator() parameter (`lam_param`).
                    for p in ast.decls.ids() {
                        if ast.decls.get(p).kind() == DeclKind::ParmVar
                            && ast.decls.get(p).ctx() == Some(m)
                        {
                            saw_two_level_param = true;
                            assert!(
                                ast.in_failed_substitution(p),
                                "{tag}: failed closure operator() param"
                            );
                        }
                        if ast.decls.get(p).kind() == DeclKind::CXXRecord
                            && name_of(p) == Some("Loc")
                            && ast.decls.get(p).ctx() == Some(m)
                        {
                            saw_local_class = true;
                            assert!(ast.in_failed_substitution(p), "{tag}: local class Loc");
                            for lm in ast.decls.members(p) {
                                if ast.decls.get(lm).kind() == DeclKind::Field
                                    && name_of(lm) == Some("fld")
                                {
                                    saw_local_field = true;
                                    assert!(
                                        ast.in_failed_substitution(lm),
                                        "{tag}: local class field"
                                    );
                                }
                                if ast.decls.get(lm).kind() == DeclKind::CXXMethod
                                    && name_of(lm) == Some("get")
                                {
                                    saw_local_method = true;
                                    assert!(
                                        ast.in_failed_substitution(lm),
                                        "{tag}: local class method"
                                    );
                                }
                            }
                        }
                    }
                } else if mk == DeclKind::Field {
                    saw_capture_field = true;
                    assert!(ast.in_failed_substitution(m), "{tag}: failed closure capture field");
                }
            }
        }
        assert!(saw_call_op, "{tag}: expected failed closure call operator");
        assert!(saw_capture_field, "{tag}: expected failed closure capture field");
        assert!(saw_two_level_param, "{tag}: expected failed closure call operator parameter");
        assert!(saw_local_class, "{tag}: expected local class inside failed signature lambda");
        assert!(saw_local_field, "{tag}: expected field of local class");
        assert!(saw_local_method, "{tag}: expected method of local class");

        // Negatives: template, pattern, successful sibling spec, and closures/locals in
        // both the pattern and the successful sibling spec.
        assert!(!ast.in_failed_substitution(ast.tu), "{tag}: translation unit");
        assert!(!ast.in_failed_substitution(ft), "{tag}: function template");
        assert!(!ast.in_failed_substitution(pattern), "{tag}: pattern");
        assert!(!ast.in_failed_substitution(ok_spec), "{tag}: successful sibling spec");
        let ok_closures: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord
                    && ast.closure_owner(d) == Some(ok_spec)
            })
            .collect();
        assert!(!ok_closures.is_empty(), "{tag}: expected closure(s) owned by ok_spec");
        for &c in &ok_closures {
            assert!(!ast.in_failed_substitution(c), "{tag}: ok_spec closure");
            for m in ast.decls.members(c) {
                assert!(!ast.in_failed_substitution(m), "{tag}: ok_spec closure member");
            }
        }
        let pat_closures: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord
                    && ast.closure_owner(d) == Some(pattern)
            })
            .collect();
        assert!(!pat_closures.is_empty(), "{tag}: expected pattern closure(s)");
        for &c in &pat_closures {
            assert!(!ast.in_failed_substitution(c), "{tag}: pattern closure");
        }
    };

    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        check_ast(fe.ast, "textual");
        // PCH snapshot carries `subst_failed` and `closure_owner` verbatim.
        let bytes = kiln_snap::to_bytes(fe.ast);
        let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
        check_ast(&restored, "pch_snapshot");
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // Lambda in a default argument of a failed signature (direct default-arg case
    // where a parameter's default argument contains a lambda).
    {
        let def_src = "\
template<class T, class = decltype([](T x) { return x; }(T{}))>
auto with_def_lam(T x) -> decltype(x.nope());
int with_def_lam(...) { return 0; }
int use_def() { return with_def_lam(1); }
";
        let dir2 = scratch("in_failed_subst_def_lam");
        let file2 = dir2.join("t.cpp");
        std::fs::write(&file2, def_src).unwrap();
        let cl2: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            file2.to_str().unwrap(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let r2 = run_front_end("kiln++", &cl2, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let failed_spec = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .find(|&(_, k)| k == SubstFailedKind::FunctionSignature)
                .map(|(d, _)| d)
                .expect("expected failed with_def_lam spec");
            assert!(ast.in_failed_substitution(failed_spec));
            let def_param_closures: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.closure_owner(d) == Some(failed_spec)
                })
                .collect();
            for &c in &def_param_closures {
                assert!(ast.in_failed_substitution(c));
                for m in ast.decls.members(c) {
                    assert!(ast.in_failed_substitution(m));
                }
            }
            let rep = audit_ast(ast, fe.sm);
            assert_contract_clean("def_lam_failed_sig", &rep);
        })
        .unwrap();
        assert_eq!(r2.errors, 0, "{:?}", r2.first_error);
    }

    // C++20 module image (interface-internal failed function-template signature
    // with no closure and no trap declaration): presence in a BMI consumer is
    // unspecified (spec/ast.md §4.1); without an exported partial specialization,
    // the image currently carries 0 failed-substitution declarations (checked as
    // an observed change detector), while a consumer that triggers its own
    // SFINAE failure marks its new specialization.
    {
        let mdir = scratch("in_failed_subst_mod");
        let mod_src = "\
export module failed_subst_mod;
export struct Good { int nope() const { return 1; } };
export template<class T> auto mod_probe(T x) -> decltype(x.nope());
export int mod_probe(...) { return -1; }
int internal_sfinae_trigger() { return mod_probe(0); }
";
        std::fs::write(mdir.join("m.cppm"), mod_src).unwrap();
        std::fs::write(
            mdir.join("clean_use.cpp"),
            "import failed_subst_mod;\nint ok() { Good g{}; return mod_probe(g); }\n",
        )
        .unwrap();
        std::fs::write(
            mdir.join("fail_use.cpp"),
            "import failed_subst_mod;\nint both() { Good g{}; return mod_probe(0) + mod_probe(g); }\n",
        )
        .unwrap();
        let pcm = mdir.join("m.pcm");
        let pcm_str = pcm.to_str().unwrap();
        let (code, _, err) = kiln(
            &mdir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "m.cppm",
                "-o",
                pcm_str,
            ],
        );
        assert_eq!(code, 0, "module precompile failed:\n{err}");
        let mod_file = format!("-fmodule-file=failed_subst_mod={pcm_str}");

        // Observed, not specified by spec 4.1: without an exported partial
        // specialization, this module currently carries 0 failed-substitution
        // declarations into a consumer that triggers no new failure (change
        // detector; update with image).
        let cl_clean: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-bmi-image",
            &mod_file,
            mdir.join("clean_use.cpp").to_str().unwrap(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let rc = run_front_end("kiln++", &cl_clean, FrontEndOptions::default(), |fe| {
            assert!(
                fe.ast.decls.subst_failed_decls().is_empty(),
                "observed change detector (not specified by spec 4.1): expected 0 carried subst_failed decls here, got {:?}",
                fe.ast.decls.subst_failed_decls()
            );
            for d in fe.ast.decls.ids() {
                assert!(!fe.ast.in_failed_substitution(d));
            }
        })
        .unwrap();
        assert_eq!(rc.errors, 0, "{:?}", rc.first_error);

        // Consumer that triggers its own SFINAE failure + a succeeding sibling:
        let cl_fail: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-bmi-image",
            &mod_file,
            mdir.join("fail_use.cpp").to_str().unwrap(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let rf = run_front_end("kiln++", &cl_fail, FrontEndOptions::default(), |fe| {
            let ast = fe.ast;
            let failed = ast.decls.subst_failed_decls();
            assert_eq!(failed.len(), 1, "expected 1 consumer failed spec: {failed:?}");
            assert!(ast.in_failed_substitution(failed[0].0));
            let ft = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "mod_probe")
                })
                .expect("imported mod_probe template");
            assert!(!ast.in_failed_substitution(ft));
            let ok_spec = ast
                .templates
                .specs_of(ft)
                .iter()
                .copied()
                .find(|&s| s != failed[0].0)
                .expect("successful mod_probe<Good>");
            assert!(!ast.in_failed_substitution(ok_spec));
        })
        .unwrap();
        assert_eq!(rf.errors, 0, "{:?}", rf.first_error);
    }

    // C++20 module image & PCH snapshot carrying an interface-internal failed
    // trial that builds a lambda closure: the BMI module image and PCH snapshot
    // both carry `lam<int>` (`FunctionSignature`) and its closure
    // (`LocalOfFailedSignature`) with `closure_owner`, `in_failed_substitution`
    // answers `true` for them and their parameters, and `audit_ast` passes both
    // rules (i)/(ii) cleanly with keys off and on.
    {
        let check_failed_lam_ast = |ast: &Ast, sm: &SourceManager, tag: &str| {
            let name_of = |d: DeclId| -> Option<&str> {
                ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s))
            };
            let failed = ast.decls.subst_failed_decls();
            let lam_spec = failed
                .iter()
                .find(|&&(d, k)| {
                    k == SubstFailedKind::FunctionSignature && name_of(d) == Some("lam")
                })
                .map_or_else(
                    || {
                        panic!(
                            "{tag}: expected imported failed lam<int> FunctionSignature: {failed:?}"
                        )
                    },
                    |&(d, _)| d,
                );
            let closure = failed
                .iter()
                .find(|&&(d, k)| {
                    k == SubstFailedKind::LocalOfFailedSignature
                        && ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.closure_owner(d) == Some(lam_spec)
                })
                .map_or_else(
                    || {
                        panic!(
                            "{tag}: expected imported LocalOfFailedSignature closure owned by lam<int>: {failed:?}"
                        )
                    },
                    |&(d, _)| d,
                );
            assert!(ast.in_failed_substitution(lam_spec), "{tag}: lam_spec");
            assert!(ast.in_failed_substitution(closure), "{tag}: closure");
            let mut saw_param = false;
            for d in ast.decls.ids() {
                if ast.decls.get(d).kind() == DeclKind::ParmVar {
                    let ctx = ast.decls.get(d).ctx();
                    if ctx == Some(lam_spec)
                        || ctx.is_some_and(|c| ast.decls.get(c).ctx() == Some(closure))
                    {
                        saw_param = true;
                        assert!(
                            ast.in_failed_substitution(d),
                            "{tag}: parameter {d:?} of failed lam/closure"
                        );
                    }
                }
            }
            assert!(saw_param, "{tag}: expected parameter(s) under failed lam/closure");
            for m in ast.decls.members(closure) {
                assert!(ast.in_failed_substitution(m), "{tag}: closure member {m:?}");
            }
            let rep = audit_ast(ast, sm);
            assert_contract_clean(tag, &rep);
            assert!(
                rep.reachable_error_types_via_failed >= 1,
                "{tag}: expected reachable error type via failed lam<int>"
            );
        };

        // Module image producer + consumer (keys OFF and ON), both without
        // and with an unrelated exported partial specialization (spec 4.1
        // presence guarantee for kinds 1/5 closures under both image conditions).
        for (cond_tag, extra_partial) in [
            ("no_z", ""),
            (
                "plus_z",
                "export template<class T, class U> struct Z {};\nexport template<class T> struct Z<T, int> {};\n",
            ),
        ] {
            let mod_name = format!("m_failed_lam_{cond_tag}");
            let mdir = scratch(&format!("in_failed_subst_mod_lam_{cond_tag}"));
            let mod_src = format!(
                "export module {mod_name};\n\
                 {extra_partial}\
                 template<class T> auto lam(T x) -> decltype([](T y) -> decltype(y.nope()) {{ return 0; }}(x));\n\
                 int lam(...);\n\
                 export int internal_trigger() {{ int a = 0; return lam(a); }}\n"
            );
            let use_src = format!(
                "import {mod_name};\n\
                 int u() {{ return internal_trigger(); }}\n"
            );
            std::fs::write(mdir.join("m.cppm"), &mod_src).unwrap();
            std::fs::write(mdir.join("use.cpp"), &use_src).unwrap();
            let pcm = mdir.join(format!("{mod_name}.pcm"));
            let pcm_str = pcm.to_str().unwrap();
            let (code, _, err) = kiln(
                &mdir,
                &[
                    "-std=c++20",
                    "--target=aarch64-unknown-linux-gnu",
                    "-fkiln-bmi-image",
                    "--precompile",
                    "-x",
                    "c++-module",
                    "m.cppm",
                    "-o",
                    pcm_str,
                ],
            );
            assert_eq!(code, 0, "{mod_name} precompile failed:\n{err}");
            let mod_file = format!("-fmodule-file={mod_name}={pcm_str}");
            for keys in [false, true] {
                let cl: Vec<String> = [
                    "-fsyntax-only",
                    "-std=c++20",
                    "--target=aarch64-unknown-linux-gnu",
                    "-fkiln-bmi-image",
                    &mod_file,
                    mdir.join("use.cpp").to_str().unwrap(),
                ]
                .into_iter()
                .map(str::to_owned)
                .collect();
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = keys;
                opts.odr_uses = true;
                let r = run_front_end("kiln++", &cl, opts, |fe| {
                    check_failed_lam_ast(
                        fe.ast,
                        fe.sm,
                        &format!("module_failed_lam_{cond_tag}[keys={keys}]"),
                    );
                })
                .unwrap();
                assert_eq!(
                    r.errors, 0,
                    "module_failed_lam_{cond_tag}[keys={keys}]: {:?}",
                    r.first_error
                );
                assert_eq!(r.unit_end, UnitEnd::Complete);
            }
        }

        // PCH snapshot round-trip of the same shape (keys OFF and ON).
        let pdir = scratch("in_failed_subst_pch_lam");
        let hdr_src = "\
#pragma once
template<class T> auto lam(T x) -> decltype([](T y) -> decltype(y.nope()) { return 0; }(x));
int lam(...);
inline int internal_trigger() { int a = 0; return lam(a); }
";
        let main_src = "int u() { return internal_trigger(); }\n";
        std::fs::write(pdir.join("h.h"), hdr_src).unwrap();
        std::fs::write(pdir.join("use.cpp"), main_src).unwrap();
        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-include",
                pdir.join("h.h").to_str().unwrap(),
                pdir.join("use.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                let bytes = kiln_snap::to_bytes(fe.ast);
                let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
                check_failed_lam_ast(&restored, fe.sm, &format!("pch_failed_lam[keys={keys}]"));
            })
            .unwrap();
            assert_eq!(r.errors, 0, "pch_failed_lam[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
        }
    }

    // C++20 module image & PCH snapshot carrying interface-internal failed
    // `requires`-expression statement-expression trials that produce kind 6
    // (`OtherTrapped`) trap declarations (structured bindings and their hidden
    // `Var`, range-for loop variable, `if` init-statement variable with failing
    // initializer, and dependent CTAD variable): both BMI import and PCH
    // restore preserve the `OtherTrapped` marks with `in_failed_substitution ==
    // false` and pass rules (i)/(ii) cleanly with keys off and on.
    {
        let check_trapped_carry_ast = |ast: &Ast, sm: &SourceManager, tag: &str| {
            let name_of = |d: DeclId| -> Option<&str> {
                ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s))
            };
            let failed = ast.decls.subst_failed_decls();
            assert_eq!(
                failed.len(),
                6,
                "{tag}: expected 6 carried OtherTrapped decls, got {failed:?}"
            );
            let mut saw_binding_a = false;
            let mut saw_binding_b = false;
            let mut saw_hidden_var = false;
            let mut saw_rfor_var_e = false;
            let mut saw_if_init_var_v = false;
            let mut saw_ctad_var_b = false;
            for &(d, kind) in &failed {
                assert_eq!(
                    kind,
                    SubstFailedKind::OtherTrapped,
                    "{tag}: expected OtherTrapped on {d:?}"
                );
                assert!(
                    !ast.in_failed_substitution(d),
                    "{tag}: OtherTrapped decl {d:?} must not satisfy in_failed_substitution"
                );
                let dk = ast.decls.get(d).kind();
                let nm = name_of(d);
                let has_err_ty = ast.decls.get(d).ty().is_some_and(|q| is_error_type(ast, q.ty()));
                match (dk, nm) {
                    (DeclKind::Binding, Some("a")) => {
                        assert!(has_err_ty, "{tag}: expected error type on Binding a");
                        saw_binding_a = true;
                    }
                    (DeclKind::Binding, Some("b")) => {
                        assert!(has_err_ty, "{tag}: expected error type on Binding b");
                        saw_binding_b = true;
                    }
                    (DeclKind::Var, None) => {
                        saw_hidden_var = true;
                    }
                    (DeclKind::Var, Some("e")) => {
                        assert!(has_err_ty, "{tag}: expected error type on range-for Var e");
                        saw_rfor_var_e = true;
                    }
                    (DeclKind::Var, Some("v")) => {
                        saw_if_init_var_v = true;
                    }
                    (DeclKind::Var, Some("b")) => {
                        assert!(has_err_ty, "{tag}: expected error type on CTAD Var b");
                        saw_ctad_var_b = true;
                    }
                    other => panic!("{tag}: unexpected carried subst_failed decl {other:?}"),
                }
            }
            assert!(saw_binding_a, "{tag}: missing OtherTrapped Binding a");
            assert!(saw_binding_b, "{tag}: missing OtherTrapped Binding b");
            assert!(saw_hidden_var, "{tag}: missing OtherTrapped hidden Var");
            assert!(saw_rfor_var_e, "{tag}: missing OtherTrapped range-for Var e");
            assert!(saw_if_init_var_v, "{tag}: missing OtherTrapped if-init Var v");
            assert!(saw_ctad_var_b, "{tag}: missing OtherTrapped CTAD Var b");
            let rep = audit_ast(ast, sm);
            assert_contract_clean(tag, &rep);
            assert!(
                rep.reachable_error_types_via_failed >= 1,
                "{tag}: expected reachable error types via carried OtherTrapped decls"
            );
        };

        // Module image producer + consumer (keys OFF and ON).
        // Module image producer + consumer (keys OFF and ON), both without
        // and with an unrelated exported partial specialization (spec 4.1
        // presence guarantee for kind 6 trap decls under both image conditions).
        for (cond_tag, extra_partial) in [
            ("no_z", ""),
            (
                "plus_z",
                "export template<class T, class U> struct Z {};\nexport template<class T> struct Z<T, int> {};\n",
            ),
        ] {
            let mod_name = format!("trap_carry_mod_{cond_tag}");
            let mdir = scratch(&format!("in_failed_subst_mod_trap_carry_{cond_tag}"));
            let mod_src = format!(
                "export module {mod_name};\n\
                 {extra_partial}\
                 template<class T> struct TrapBox {{ TrapBox(T*); }};\n\
                 template<class T> constexpr bool p_sbind() {{\n\
                   return requires(T x) {{ ({{ auto [a, b] = x; a; }}); }};\n\
                 }}\n\
                 template<class T> constexpr bool p_rfor() {{\n\
                   return requires(T x) {{ ({{ for (auto e : x) {{}} 0; }}); }};\n\
                 }}\n\
                 template<class T> constexpr bool p_if_init() {{\n\
                   return requires(T x) {{ ({{ if (auto v = x.nope; v) {{}} 0; }}); }};\n\
                 }}\n\
                 template<class T> constexpr bool p_ctad() {{\n\
                   return requires(T x) {{ ({{ TrapBox b(x); b; }}); }};\n\
                 }}\n\
                 export int trig() {{\n\
                   return (p_sbind<int>() ? 1 : 0)\n\
                       + (p_rfor<int>() ? 2 : 0)\n\
                       + (p_if_init<int>() ? 4 : 0)\n\
                       + (p_ctad<int>() ? 8 : 0);\n\
                 }}\n"
            );
            let use_src = format!(
                "import {mod_name};\n\
                 int u() {{ return trig(); }}\n"
            );
            std::fs::write(mdir.join("m.cppm"), &mod_src).unwrap();
            std::fs::write(mdir.join("use.cpp"), &use_src).unwrap();
            let pcm = mdir.join(format!("{mod_name}.pcm"));
            let pcm_str = pcm.to_str().unwrap();
            let (code, _, err) = kiln(
                &mdir,
                &[
                    "-std=c++20",
                    "--target=aarch64-unknown-linux-gnu",
                    "-fkiln-bmi-image",
                    "--precompile",
                    "-x",
                    "c++-module",
                    "m.cppm",
                    "-o",
                    pcm_str,
                ],
            );
            assert_eq!(code, 0, "{mod_name} precompile failed:\n{err}");
            let mod_file = format!("-fmodule-file={mod_name}={pcm_str}");
            for keys in [false, true] {
                let cl: Vec<String> = [
                    "-fsyntax-only",
                    "-std=c++20",
                    "--target=aarch64-unknown-linux-gnu",
                    "-fkiln-bmi-image",
                    &mod_file,
                    mdir.join("use.cpp").to_str().unwrap(),
                ]
                .into_iter()
                .map(str::to_owned)
                .collect();
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = keys;
                opts.odr_uses = true;
                let r = run_front_end("kiln++", &cl, opts, |fe| {
                    check_trapped_carry_ast(
                        fe.ast,
                        fe.sm,
                        &format!("module_trap_carry_{cond_tag}[keys={keys}]"),
                    );
                })
                .unwrap();
                assert_eq!(
                    r.errors, 0,
                    "module_trap_carry_{cond_tag}[keys={keys}]: {:?}",
                    r.first_error
                );
                assert_eq!(r.unit_end, UnitEnd::Complete);
            }
        }

        // PCH snapshot round-trip of the same shapes (keys OFF and ON).
        let pdir = scratch("in_failed_subst_pch_trap_carry");
        let hdr_src = "\
#pragma once
template<class T> struct TrapBox { TrapBox(T*); };
template<class T> constexpr bool p_sbind() {
  return requires(T x) { ({ auto [a, b] = x; a; }); };
}
template<class T> constexpr bool p_rfor() {
  return requires(T x) { ({ for (auto e : x) {} 0; }); };
}
template<class T> constexpr bool p_if_init() {
  return requires(T x) { ({ if (auto v = x.nope; v) {} 0; }); };
}
template<class T> constexpr bool p_ctad() {
  return requires(T x) { ({ TrapBox b(x); b; }); };
}
inline int trig() {
  return (p_sbind<int>() ? 1 : 0)
      + (p_rfor<int>() ? 2 : 0)
      + (p_if_init<int>() ? 4 : 0)
      + (p_ctad<int>() ? 8 : 0);
}
";
        let main_src = "int u() { return trig(); }\n";
        std::fs::write(pdir.join("h.h"), hdr_src).unwrap();
        std::fs::write(pdir.join("use.cpp"), main_src).unwrap();
        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-include",
                pdir.join("h.h").to_str().unwrap(),
                pdir.join("use.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                let bytes = kiln_snap::to_bytes(fe.ast);
                let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
                check_trapped_carry_ast(&restored, fe.sm, &format!("pch_trap_carry[keys={keys}]"));
            })
            .unwrap();
            assert_eq!(r.errors, 0, "pch_trap_carry[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
        }
    }
}

/// WP-5507: pins C++20 BMI vs. PCH snapshot carry for failed partial
/// specialization choices (kinds 3 `VariablePartialAmbiguity` and 4
/// `ClassPartialAmbiguity`) and kind 2 (`ExplicitSpecifier`):
/// - Textual interface unit holds the marked `INVALID` specializations.
/// - BMI consumer calling only the exported trigger receives NONE of them
///   (`subst_failed_decls()` empty, no `INVALID` decls, rules (i)/(ii) clean).
/// - BMI consumer that re-instantiates the exported templates runs the failed
///   choices locally and gets its own marked specializations with clean audit.
/// - PCH snapshot restore preserves all three marked `INVALID` specializations
///   and identical `in_failed_substitution` answers.
#[test]
#[allow(clippy::too_many_lines, reason = "pins kinds 2, 3, 4 across textual, BMI, and PCH")]
fn bmi_and_pch_carry_for_partial_ambiguity_and_explicit_specifier() {
    use kiln_ast::decl::{DeclFlags, DeclKind, SubstFailedKind};

    let check_has_marked_all_three = |ast: &Ast, sm: &SourceManager, tag: &str| {
        let rep = audit_ast(ast, sm);
        assert_contract_clean(tag, &rep);

        let mut saw_k2 = false;
        let mut saw_k3 = false;
        let mut saw_k4 = false;
        for (d, kind) in ast.decls.subst_failed_decls() {
            assert!(ast.decls.get(d).has(DeclFlags::INVALID), "{tag}: marked {d:?} not INVALID");
            match kind {
                SubstFailedKind::ExplicitSpecifier => {
                    assert_eq!(ast.decls.get(d).kind(), DeclKind::CXXConstructor, "{tag}");
                    assert!(ast.in_failed_substitution(d), "{tag}: kind 2 must read true");
                    saw_k2 = true;
                }
                SubstFailedKind::VariablePartialAmbiguity => {
                    assert_eq!(ast.decls.get(d).kind(), DeclKind::Var, "{tag}");
                    assert!(ast.in_failed_substitution(d), "{tag}: kind 3 must read true");
                    saw_k3 = true;
                }
                SubstFailedKind::ClassPartialAmbiguity => {
                    assert_eq!(ast.decls.get(d).kind(), DeclKind::CXXRecord, "{tag}");
                    assert!(!ast.in_failed_substitution(d), "{tag}: kind 4 must read false");
                    saw_k4 = true;
                }
                _ => {}
            }
        }
        assert!(saw_k2, "{tag}: expected ExplicitSpecifier (kind 2) marked decl");
        assert!(saw_k3, "{tag}: expected VariablePartialAmbiguity (kind 3) marked decl");
        assert!(saw_k4, "{tag}: expected ClassPartialAmbiguity (kind 4) marked decl");
    };

    let check_bmi_trigger_carries_none = |ast: &Ast, sm: &SourceManager, tag: &str| {
        let rep = audit_ast(ast, sm);
        assert_contract_clean(tag, &rep);
        let marked = ast.decls.subst_failed_decls();
        assert!(
            marked.is_empty(),
            "{tag}: expected empty subst_failed_decls() in BMI trigger-only consumer, got {marked:?}"
        );
        for d in ast.decls.ids() {
            assert!(
                !ast.decls.get(d).has(DeclFlags::INVALID),
                "{tag}: unexpected INVALID decl {d:?} ({:?}) in BMI trigger-only consumer",
                ast.decls.get(d).kind()
            );
        }
    };

    let shared_decls = "\
template<class T, class U> constexpr int vt = 0;
template<class T> constexpr int vt<T, int> = 1;
template<class U> constexpr int vt<int, U> = 2;
template<class T> concept HasVt = requires { vt<T, int>; };

template<class T, class U> struct AmbCls {};
template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };
template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };
template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };

struct ExplS {
  template<class T> explicit(T::value) ExplS(T);
  ExplS(...) {}
};
";

    // 1. Textual unit: holds all three marked INVALID specializations (kinds 2, 3, 4).
    let tdir = scratch("wp5507_textual");
    let textual_src = format!(
        "{shared_decls}\
         int trig() {{\n\
           ExplS s(0);\n\
           (void)s;\n\
           return (HasVt<int> ? 1 : 0) + (HasAmb<int> ? 2 : 0);\n\
         }}\n"
    );
    std::fs::write(tdir.join("t.cpp"), &textual_src).unwrap();
    for keys in [false, true] {
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            tdir.join("t.cpp").to_str().unwrap(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = keys;
        opts.odr_uses = true;
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            check_has_marked_all_three(fe.ast, fe.sm, &format!("textual[keys={keys}]"));
        })
        .unwrap();
        assert_eq!(r.errors, 0, "textual[keys={keys}]: {:?}", r.first_error);
        assert_eq!(r.unit_end, UnitEnd::Complete);
    }

    // 2. C++20 BMI module interfaces:
    // 2a. Interface-internal (non-exported) kinds 3, 4, and 2 in isolated modules:
    //     Observed, not specified by spec 4.1: a change here is a change detector,
    //     update with the image. A consumer instantiating an exported wrapper template
    //     runs the failed choice locally and gets its own marked INVALID specialization
    //     with a clean audit.
    for (mod_name, body_src, reinst_call, want_kind, want_decl_kind, want_in_failed) in [
        (
            "wp5507_k3",
            "export module wp5507_k3;\n\
             template<class T, class U> constexpr int vt = 0;\n\
             template<class T> constexpr int vt<T, int> = 1;\n\
             template<class U> constexpr int vt<int, U> = 2;\n\
             template<class T> concept HasVt = requires { vt<T, int>; };\n\
             export int trig() { return HasVt<int> ? 1 : 0; }\n\
             export template<class X> int run_wrap() { return HasVt<X> ? 1 : 0; }\n",
            "run_wrap<int>()",
            SubstFailedKind::VariablePartialAmbiguity,
            DeclKind::Var,
            true,
        ),
        (
            "wp5507_k4",
            "export module wp5507_k4;\n\
             template<class T, class U> struct AmbCls {};\n\
             template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };\n\
             template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };\n\
             template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };\n\
             export int trig() { return HasAmb<int> ? 1 : 0; }\n\
             export template<class X> int run_wrap() { return HasAmb<X> ? 1 : 0; }\n",
            "run_wrap<int>()",
            SubstFailedKind::ClassPartialAmbiguity,
            DeclKind::CXXRecord,
            false,
        ),
        (
            "wp5507_k2",
            "export module wp5507_k2;\n\
             struct ExplS {\n\
               template<class T> explicit(T::value) ExplS(T);\n\
               ExplS(...) {}\n\
             };\n\
             export int trig() { ExplS s(0); (void)s; return 0; }\n\
             export template<class X> int run_wrap(X x) { ExplS s(x); (void)s; return 0; }\n",
            "run_wrap(0)",
            SubstFailedKind::ExplicitSpecifier,
            DeclKind::CXXConstructor,
            true,
        ),
    ] {
        let idir = scratch(mod_name);
        let use_src = format!("import {mod_name};\nint u() {{ return trig(); }}\n");
        let reinst_src = format!("import {mod_name};\nint u() {{ return {reinst_call}; }}\n");
        std::fs::write(idir.join("m.cppm"), body_src).unwrap();
        std::fs::write(idir.join("use.cpp"), &use_src).unwrap();
        std::fs::write(idir.join("reinst.cpp"), &reinst_src).unwrap();
        let pcm = idir.join(format!("{mod_name}.pcm"));
        let pcm_str = pcm.to_str().unwrap();
        let (code, _, err) = kiln(
            &idir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "m.cppm",
                "-o",
                pcm_str,
            ],
        );
        assert_eq!(code, 0, "{mod_name} precompile failed:\n{err}");
        let mod_file = format!("-fmodule-file={mod_name}={pcm_str}");
        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                &mod_file,
                idir.join("use.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                check_bmi_trigger_carries_none(
                    fe.ast,
                    fe.sm,
                    &format!("{mod_name}_trig[keys={keys}]"),
                );
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{mod_name}[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);

            let cl_re: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                &mod_file,
                idir.join("reinst.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts_re = FrontEndOptions::default();
            opts_re.written_refs = true;
            opts_re.written_ref_keys = keys;
            opts_re.odr_uses = true;
            let r_re = run_front_end("kiln++", &cl_re, opts_re, |fe| {
                let tag = format!("{mod_name}_reinst[keys={keys}]");
                let rep = audit_ast(fe.ast, fe.sm);
                assert_contract_clean(&tag, &rep);
                let hits: Vec<_> = fe
                    .ast
                    .decls
                    .subst_failed_decls()
                    .into_iter()
                    .filter(|&(_, k)| k == want_kind)
                    .collect();
                assert!(!hits.is_empty(), "{tag}: expected local {want_kind:?} decl");
                for (d, _) in hits {
                    assert!(fe.ast.decls.get(d).has(DeclFlags::INVALID), "{tag}");
                    assert_eq!(fe.ast.decls.get(d).kind(), want_decl_kind, "{tag}");
                    assert_eq!(fe.ast.in_failed_substitution(d), want_in_failed, "{tag}");
                }
            })
            .unwrap();
            assert_eq!(r_re.errors, 0, "{mod_name}_reinst[keys={keys}]: {:?}", r_re.first_error);
            assert_eq!(r_re.unit_end, UnitEnd::Complete);
        }
    }

    // 2b. Exported templates and partials in one module interface:
    //     Observed, not specified by spec 4.1: a change here is a change detector,
    //     update with the image. Both trigger-only and re-instantiating consumers
    //     audit clean and every carried failed specialization keeps its subst_failed mark.
    let mdir = scratch("wp5507_bmi_exported");
    let mod_src = "\
export module wp5507_mod;
export template<class T, class U> constexpr int vt = 0;
export template<class T> constexpr int vt<T, int> = 1;
export template<class U> constexpr int vt<int, U> = 2;
export template<class T> concept HasVt = requires { vt<T, int>; };
export template<class T, class U> struct AmbCls {};
export template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };
export template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };
export template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };
export struct ExplS {
  template<class T> explicit(T::value) ExplS(T);
  ExplS(...) {}
};
export int trig() {
  ExplS s(0);
  (void)s;
  return (HasVt<int> ? 1 : 0) + (HasAmb<int> ? 2 : 0);
}
";
    let use_trig = "import wp5507_mod;\nint u() { return trig(); }\n";
    let use_reinst = "\
import wp5507_mod;
int u_reinst() {
  ExplS s(0);
  (void)s;
  return (HasVt<int> ? 1 : 0) + (HasAmb<int> ? 2 : 0);
}
";
    std::fs::write(mdir.join("m.cppm"), mod_src).unwrap();
    std::fs::write(mdir.join("use_trig.cpp"), use_trig).unwrap();
    std::fs::write(mdir.join("use_reinst.cpp"), use_reinst).unwrap();
    let pcm = mdir.join("wp5507_mod.pcm");
    let pcm_str = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &mdir,
        &[
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m.cppm",
            "-o",
            pcm_str,
        ],
    );
    assert_eq!(code, 0, "wp5507_mod precompile failed:\n{err}");
    let mod_file = format!("-fmodule-file=wp5507_mod={pcm_str}");
    for keys in [false, true] {
        for (tag, file) in [("bmi_exp_trig", "use_trig.cpp"), ("bmi_exp_reinst", "use_reinst.cpp")]
        {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                &mod_file,
                mdir.join(file).to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                check_has_marked_all_three(fe.ast, fe.sm, &format!("{tag}[keys={keys}]"));
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{tag}[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
        }
    }

    // 3. PCH snapshot round-trip: restores full arena, preserving kinds 2, 3, and 4 identically.
    //    Verified both through real .pch snapshot restore (continue_preprocessed) and in-memory
    //    kiln_snap decode, keys OFF and ON.
    let pdir = scratch("wp5507_pch");
    let hdr_src = format!(
        "#pragma once\n{shared_decls}\
         inline int trig() {{\n\
           ExplS s(0);\n\
           (void)s;\n\
           return (HasVt<int> ? 1 : 0) + (HasAmb<int> ? 2 : 0);\n\
         }}\n"
    );
    let main_src = "int u() { return trig(); }\n";
    std::fs::write(pdir.join("h.h"), &hdr_src).unwrap();
    std::fs::write(pdir.join("use.cpp"), main_src).unwrap();
    for keys in [false, true] {
        // 3a. Real .pch build + native snapshot restore via continue_preprocessed.
        let pch = pdir.join(if keys { "h_keys.pch" } else { "h.pch" });
        let pch_path_str = pch.to_str().unwrap();
        let mut build_args = vec![
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-written-refs",
            "-fkiln-pch-snapshot",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            pch_path_str,
        ];
        if keys {
            build_args.push("-fkiln-written-ref-keys");
        }
        let (code, _, err) = kiln(&pdir, &build_args);
        assert_eq!(code, 0, "wp5507 PCH build [keys={keys}] failed:\n{err}");

        let pch_bytes = std::fs::read(&pch).unwrap();
        let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
        let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
        let roots_start =
            kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
        let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
        let sm: SourceManager = reader.get().expect("SourceManager");
        let interner: std::sync::Arc<kiln_source::symbol::Interner> =
            reader.get().expect("Interner");
        let mut engine = kiln_diag::DiagEngine::new(
            &sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        engine.snap_restore(&mut reader).expect("DiagEngine");
        let mut pp = kiln_pp::Preprocessor::new(
            &sm,
            &engine,
            &interner,
            kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
        );
        pp.snap_restore(&mut reader).expect("Preprocessor");
        let popts = kiln_parse::ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            odr_uses: true,
            ..kiln_parse::ParseOptions::default()
        };
        let target = kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu")
            .expect("aarch64 target");
        let mut sema = kiln_parse::new_sema(
            std::sync::Arc::clone(&interner),
            &engine,
            target.clone(),
            &popts,
            kiln_parse::ConstexprLimits::default(),
        );
        sema.snap_restore(&mut reader).expect("Sema");
        let main_id = sm
            .add_virtual(pdir.join("use.cpp").to_str().unwrap(), main_src.to_owned())
            .expect("main file");
        pp.enter_next_main_file(main_id).expect("enter main file");
        let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "pch_real[keys={keys}]: consumer errors");
        check_has_marked_all_three(&tu.ast, &sm, &format!("pch_real[keys={keys}]"));

        // 3b. In-memory Ast snapshot decode.
        let bytes = kiln_snap::to_bytes(&tu.ast);
        let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
        check_has_marked_all_three(&restored, &sm, &format!("pch_snap[keys={keys}]"));
    }
}

/// Pins spec/ast.md §4.1's BMI carry property across export, partial-specialization,
/// exported-reference, and consumer re-instantiation shapes for kinds 2, 3, and 4:
/// presence in a BMI consumer is unspecified, while any present failed-trial
/// declaration MUST carry its `subst_failed` mark, `DeclFlags::INVALID`, and
/// matching `in_failed_substitution` answer with zero unmarked failed specializations
/// and a clean rules (i)/(ii) audit (WP-5507).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins BMI carry property across all seven export/reference shapes plus consumer re-instantiation"
)]
fn wp5507_bmi_carry_property_across_export_and_reference_shapes() {
    let check_property =
        |ast: &Ast, sm: &SourceManager, tag: &str, observed_total: Option<usize>| {
            let rep = audit_ast(ast, sm);
            assert_contract_clean(tag, &rep);

            let marked_map: HashMap<DeclId, SubstFailedKind> =
                ast.decls.subst_failed_decls().into_iter().collect();

            // Expected kind & in_failed_substitution per failing entity name / decl kind.
            let expected_for = |d: DeclId| -> Option<(SubstFailedKind, bool)> {
                let n = ast.decls.get(d);
                let sym_name =
                    |dn: kiln_ast::names::DeclName| dn.as_ident().map(|s| ast.symbols().as_str(s));
                match n.kind() {
                    DeclKind::Function if sym_name(n.name()) == Some("mod_probe") => {
                        Some((SubstFailedKind::FunctionSignature, true))
                    }
                    DeclKind::Var if sym_name(n.name()) == Some("vt") => {
                        Some((SubstFailedKind::VariablePartialAmbiguity, true))
                    }
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                        if sym_name(n.name()) == Some("AmbCls") =>
                    {
                        Some((SubstFailedKind::ClassPartialAmbiguity, false))
                    }
                    DeclKind::CXXConstructor => {
                        let cls = n.ctx()?;
                        if sym_name(ast.decls.get(cls).name()) == Some("ExplS") {
                            Some((SubstFailedKind::ExplicitSpecifier, true))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            };

            // Property 1: every marked declaration has INVALID set and matching kind / ifs.
            for (&d, &kind) in &marked_map {
                assert!(
                    ast.decls.get(d).has(DeclFlags::INVALID),
                    "{tag}: marked decl {d:?} ({kind:?}) missing INVALID"
                );
                let (want_kind, want_ifs) = expected_for(d)
                    .unwrap_or_else(|| panic!("{tag}: unexpected marked decl {d:?} ({kind:?})"));
                assert_eq!(kind, want_kind, "{tag}: wrong SubstFailedKind on {d:?}");
                assert_eq!(
                    ast.in_failed_substitution(d),
                    want_ifs,
                    "{tag}: wrong in_failed_substitution on {d:?}"
                );
            }

            // Property 2: every INVALID declaration of a failing name is in subst_failed_decls()
            // with the expected kind, and no specialization of a failing template/ctor exists
            // without the mark.
            for d in ast.decls.ids() {
                let Some((want_kind, want_ifs)) = expected_for(d) else { continue };
                let n = ast.decls.get(d);
                if n.has(DeclFlags::INVALID) {
                    let got = marked_map.get(&d).copied();
                    assert_eq!(
                        got,
                        Some(want_kind),
                        "{tag}: INVALID failing-name decl {d:?} missing subst_failed mark"
                    );
                    assert_eq!(ast.in_failed_substitution(d), want_ifs, "{tag}");
                } else {
                    // Only non-specialization patterns / non-template functions (like `ExplS(...)`,
                    // `mod_probe(...)`, `mod_probe<Good>`, `vt` primary pattern, `AmbCls` primary/partial
                    // patterns) may be unmarked; any failed specialization of `vt`, `AmbCls`, `ExplS`'s
                    // template ctor, or `mod_probe<int>` must be marked.
                    let is_failed_spec = (matches!(
                        n.kind(),
                        DeclKind::Var
                            | DeclKind::CXXRecord
                            | DeclKind::ClassTemplateSpecialization
                            | DeclKind::CXXConstructor
                    ) && ast.spec_info(d).is_some())
                        || (n.kind() == DeclKind::Function
                            && ast.spec_info(d).is_some()
                            && ast.decls.function(d).is_some_and(|f| {
                                ast.lists.iter::<DeclId>(f.params).any(|p| {
                                    ast.decls.get(p).ty().is_some_and(|t| {
                                        ast.types.builtin(t) == Some(BuiltinType::Int)
                                    })
                                })
                            }));
                    assert!(
                        !is_failed_spec,
                        "{tag}: unmarked failed specialization {d:?} ({:?}) leaked into consumer",
                        n.kind()
                    );
                }
            }

            // Observed, not specified by spec 4.1: a change here is a change detector,
            // update with the image.
            if let Some(want) = observed_total {
                assert_eq!(
                    marked_map.len(),
                    want,
                    "{tag}: observed subst_failed_decls count changed (update with image)"
                );
            }
        };

    let shapes: &[(&str, &str, &str, usize)] = &[
        (
            "wp5507_exp_cls",
            "export module wp5507_exp_cls;\n\
             export struct ExplS {\n\
               template<class T> explicit(T::value) ExplS(T);\n\
               ExplS(...) {}\n\
             };\n\
             export int trig() { ExplS s(0); (void)s; return 0; }\n",
            "import wp5507_exp_cls;\nint u() { return trig(); }\n",
            0,
        ),
        (
            "wp5507_exp_prim_vt",
            "export module wp5507_exp_prim_vt;\n\
             export template<class T, class U> constexpr int vt = 0;\n\
             template<class T> constexpr int vt<T, int> = 1;\n\
             template<class U> constexpr int vt<int, U> = 2;\n\
             template<class T> concept HasVt = requires { vt<T, int>; };\n\
             export int trig() { return HasVt<int> ? 1 : 0; }\n",
            "import wp5507_exp_prim_vt;\nint u() { return trig(); }\n",
            0,
        ),
        (
            "wp5507_exp_prim_amb",
            "export module wp5507_exp_prim_amb;\n\
             export template<class T, class U> struct AmbCls {};\n\
             template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };\n\
             template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };\n\
             template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };\n\
             export int trig() { return HasAmb<int> ? 1 : 0; }\n",
            "import wp5507_exp_prim_amb;\nint u() { return trig(); }\n",
            0,
        ),
        (
            "wp5507_exp_cls_plus_z",
            "export module wp5507_exp_cls_plus_z;\n\
             export template<class T, class U> struct Z {};\n\
             export template<class T> struct Z<T, int> {};\n\
             export struct ExplS {\n\
               template<class T> explicit(T::value) ExplS(T);\n\
               ExplS(...) {}\n\
             };\n\
             export int trig() { ExplS s(0); (void)s; return 0; }\n",
            "import wp5507_exp_cls_plus_z;\nint u() { return trig(); }\n",
            2,
        ),
        (
            "wp5507_exp_partials_vt",
            "export module wp5507_exp_partials_vt;\n\
             export template<class T, class U> constexpr int vt = 0;\n\
             export template<class T> constexpr int vt<T, int> = 1;\n\
             export template<class U> constexpr int vt<int, U> = 2;\n\
             export template<class T> concept HasVt = requires { vt<T, int>; };\n\
             export int trig() { return HasVt<int> ? 1 : 0; }\n",
            "import wp5507_exp_partials_vt;\nint u() { return trig(); }\n",
            1,
        ),
        (
            "wp5507_internal_plus_z",
            "export module wp5507_internal_plus_z;\n\
             export template<class T, class U> struct Z {};\n\
             export template<class T> struct Z<T, int> {};\n\
             template<class T, class U> constexpr int vt = 0;\n\
             template<class T> constexpr int vt<T, int> = 1;\n\
             template<class U> constexpr int vt<int, U> = 2;\n\
             template<class T> concept HasVt = requires { vt<T, int>; };\n\
             template<class T, class U> struct AmbCls {};\n\
             template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };\n\
             template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };\n\
             template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };\n\
             struct ExplS {\n\
               template<class T> explicit(T::value) ExplS(T);\n\
               ExplS(...) {}\n\
             };\n\
             export int trig() {\n\
               ExplS s(0);\n\
               (void)s;\n\
               return (HasVt<int> ? 1 : 0) + (HasAmb<int> ? 2 : 0);\n\
             }\n",
            "import wp5507_internal_plus_z;\nint u() { return trig(); }\n",
            4,
        ),
        (
            "wp5507_internal_named_ptr",
            "export module wp5507_internal_named_ptr;\n\
             template<class T, class U> struct AmbCls {};\n\
             template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };\n\
             template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };\n\
             export AmbCls<int, int> *p = nullptr;\n\
             template<class T> concept HasAmb = requires { AmbCls<T, int>::v; };\n\
             export int trig() { return HasAmb<int> ? 1 : 0; }\n",
            "import wp5507_internal_named_ptr;\nint u() { return trig() + (p == nullptr ? 1 : 0); }\n",
            1,
        ),
        (
            "wp5507_k1_internal_no_z",
            "export module wp5507_k1_internal_no_z;\n\
             template<class T> auto mod_probe(T x) -> decltype(x.nope());\n\
             int mod_probe(...) { return -1; }\n\
             export int trig() { return mod_probe(0); }\n",
            "import wp5507_k1_internal_no_z;\nint ok() { return trig(); }\n",
            0,
        ),
        (
            "wp5507_k1_internal_plus_z",
            "export module wp5507_k1_internal_plus_z;\n\
             export template<class T, class U> struct Z {};\n\
             export template<class T> struct Z<T, int> {};\n\
             template<class T> auto mod_probe(T x) -> decltype(x.nope());\n\
             int mod_probe(...) { return -1; }\n\
             export int trig() { return mod_probe(0); }\n",
            "import wp5507_k1_internal_plus_z;\nint ok() { return trig(); }\n",
            1,
        ),
        (
            "wp5507_k1_exported_no_z",
            "export module wp5507_k1_exported_no_z;\n\
             export struct Good { int nope() const { return 1; } };\n\
             export template<class T> auto mod_probe(T x) -> decltype(x.nope()) { return x.nope(); }\n\
             export int mod_probe(...) { return -1; }\n\
             export int trig() { return mod_probe(0); }\n",
            "import wp5507_k1_exported_no_z;\nint ok() { return trig() + mod_probe(Good{}); }\n",
            0,
        ),
        (
            "wp5507_k1_exported_plus_z",
            "export module wp5507_k1_exported_plus_z;\n\
             export template<class T, class U> struct Z {};\n\
             export template<class T> struct Z<T, int> {};\n\
             export struct Good { int nope() const { return 1; } };\n\
             export template<class T> auto mod_probe(T x) -> decltype(x.nope()) { return x.nope(); }\n\
             export int mod_probe(...) { return -1; }\n\
             export int trig() { return mod_probe(0); }\n",
            "import wp5507_k1_exported_plus_z;\nint ok() { return trig() + mod_probe(Good{}); }\n",
            1,
        ),
    ];

    for &(mod_name, mod_src, use_src, observed_count) in shapes {
        let dir = scratch(mod_name);
        std::fs::write(dir.join("m.cppm"), mod_src).unwrap();
        std::fs::write(dir.join("use.cpp"), use_src).unwrap();
        let pcm = dir.join(format!("{mod_name}.pcm"));
        let pcm_str = pcm.to_str().unwrap();
        let (code, _, err) = kiln(
            &dir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "m.cppm",
                "-o",
                pcm_str,
            ],
        );
        assert_eq!(code, 0, "{mod_name} precompile failed:\n{err}");
        let mod_file = format!("-fmodule-file={mod_name}={pcm_str}");
        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                &mod_file,
                dir.join("use.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                check_property(
                    fe.ast,
                    fe.sm,
                    &format!("{mod_name}[keys={keys}]"),
                    Some(observed_count),
                );
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{mod_name}[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
        }

        // Consumer re-instantiating the exported template/class directly:
        // verifies local re-instantiation produces marked INVALID specializations with clean audit.
        let reinst_src = match mod_name {
            "wp5507_exp_cls" => {
                Some("import wp5507_exp_cls;\nint r() { ExplS s(0); (void)s; return 0; }\n")
            }
            "wp5507_exp_partials_vt" => Some(
                "import wp5507_exp_partials_vt;\n\
                 template<class T> concept LocalHasVt = requires { vt<T, int>; };\n\
                 int r() { return LocalHasVt<int> ? 1 : 0; }\n",
            ),
            _ => None,
        };
        if let Some(reinst_src) = reinst_src {
            std::fs::write(dir.join("reinst.cpp"), reinst_src).unwrap();
            for keys in [false, true] {
                let cl: Vec<String> = [
                    "-fsyntax-only",
                    "-std=c++20",
                    "--target=aarch64-unknown-linux-gnu",
                    "-fkiln-bmi-image",
                    &mod_file,
                    dir.join("reinst.cpp").to_str().unwrap(),
                ]
                .into_iter()
                .map(str::to_owned)
                .collect();
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = keys;
                opts.odr_uses = true;
                let r = run_front_end("kiln++", &cl, opts, |fe| {
                    let tag = format!("{mod_name}_reinst[keys={keys}]");
                    check_property(fe.ast, fe.sm, &tag, None);
                    assert!(
                        !fe.ast.decls.subst_failed_decls().is_empty(),
                        "{tag}: expected consumer re-instantiation to hold marked failed decl"
                    );
                })
                .unwrap();
                assert_eq!(r.errors, 0, "{mod_name}_reinst[keys={keys}]: {:?}", r.first_error);
                assert_eq!(r.unit_end, UnitEnd::Complete);
            }
        }
    }
}

/// Pins narrowed `Ast::in_failed_substitution` (no-entity kinds 1, 2, 3, 5;
/// walking past kinds 4 and 6), Rule 2's exact form
/// `ast.in_failed_substitution(d) || ast.decls.subst_failed(d) == Some(OtherTrapped)`,
/// kind 4 (`ClassPartialAmbiguity`), kind 6 (`OtherTrapped`) self-marks and
/// discarded pack-expansion probe closures, `OdrUses::decl_edges` vs zero
/// `odr_use(Used)` / written-ref / substitution-key references, and chaining
/// through a discarded probe inside a failed signature.
#[test]
#[allow(clippy::too_many_lines, reason = "pins kinds 4/6, Rule 2, odr_uses, and chaining")]
fn narrowed_in_failed_substitution_and_kinds_4_and_6() {
    let run_both = |label: &str, src: &str, check: &(dyn Fn(&Ast, &SourceManager, bool) + Sync)| {
        for keys in [false, true] {
            let dir = scratch(label);
            let file = dir.join("t.cpp");
            std::fs::write(&file, src).unwrap();
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                file.to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                let rep = audit_ast(fe.ast, fe.sm);
                assert_contract_clean(&format!("{label}[keys={keys}]"), &rep);
                check(fe.ast, fe.sm, keys);
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{label}[keys={keys}]: {:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
        }
    };

    // 1. Self-marked kind 6 (`OtherTrapped`) carrying `Builtin(Error)`:
    //    structured binding and range-for inside a `requires` statement-expression.
    run_both(
        "kind6_sbind_requires",
        "template<class T> constexpr bool p_sbind() {\n\
           return requires(T x) { ({ auto [a, b] = x; a; }); };\n\
         }\n\
         static_assert(!p_sbind<int>());\n",
        &|ast, _sm, _keys| {
            let bindings: Vec<DeclId> = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .filter(|&(d, k)| {
                    k == SubstFailedKind::OtherTrapped
                        && ast.decls.get(d).kind() == DeclKind::Binding
                })
                .map(|(d, _)| d)
                .collect();
            assert_eq!(bindings.len(), 2, "expected 2 OtherTrapped Binding decls");
            for &b in &bindings {
                assert!(
                    !ast.in_failed_substitution(b),
                    "self-mark kind 6 is outside in_failed_substitution"
                );
                assert_eq!(ast.decls.subst_failed(b), Some(SubstFailedKind::OtherTrapped));
                assert!(
                    ast.decls.get(b).ty().is_some_and(|q| is_error_type(ast, q.ty())),
                    "expected Builtin(Error) on failed structured binding"
                );
            }
        },
    );

    run_both(
        "kind6_range_for_requires",
        "template<class T> constexpr bool p_range() {\n\
           return requires(T x) { ({ for (auto e : x) {} 0; }); };\n\
         }\n\
         static_assert(!p_range<int>());\n",
        &|ast, _sm, _keys| {
            let vars: Vec<DeclId> = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .filter(|&(d, k)| {
                    k == SubstFailedKind::OtherTrapped && ast.decls.get(d).kind() == DeclKind::Var
                })
                .map(|(d, _)| d)
                .collect();
            assert_eq!(vars.len(), 1, "expected 1 OtherTrapped range-for Var");
            let v = vars[0];
            assert!(!ast.in_failed_substitution(v));
            assert_eq!(ast.decls.subst_failed(v), Some(SubstFailedKind::OtherTrapped));
            assert!(
                ast.decls.get(v).ty().is_some_and(|q| is_error_type(ast, q.ty())),
                "expected Builtin(Error) on failed range-for loop variable"
            );
        },
    );

    // 2. Dependent CTAD inside a `requires` statement-expression.
    run_both(
        "kind6_dependent_ctad_requires",
        "template<class T> struct Box { Box(T*); };\n\
         template<class T> constexpr bool p_ctad() {\n\
           return requires(T x) { ({ Box b(x); b; }); };\n\
         }\n\
         static_assert(!p_ctad<int>());\n",
        &|ast, _sm, _keys| {
            let ctad_vars: Vec<DeclId> = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .filter(|&(d, k)| {
                    k == SubstFailedKind::OtherTrapped && ast.decls.get(d).kind() == DeclKind::Var
                })
                .map(|(d, _)| d)
                .collect();
            assert!(!ctad_vars.is_empty(), "expected OtherTrapped CTAD Var in requires");
            for &v in &ctad_vars {
                assert!(!ast.in_failed_substitution(v));
            }
        },
    );

    // 3. Kind 4 (`ClassPartialAmbiguity`): nameable incomplete type `Record(d)`,
    //    no definition/members/bases, in `specs_of`, 0 error types, 0 descendants,
    //    `in_failed_substitution == false`; pointer live-use (`AmbCls<int, int> *p`)
    //    remains valid and non-dead.
    run_both(
        "kind4_class_partial_ambiguity",
        "template<class T, class U> struct AmbCls {};\n\
         template<class T> struct AmbCls<T, int> {};\n\
         template<class U> struct AmbCls<int, U> {};\n\
         template<class T> concept HasAmbCls = requires { sizeof(AmbCls<T, int>); };\n\
         static_assert(!HasAmbCls<int>);\n\
         AmbCls<int, int> *p = nullptr;\n",
        &|ast, _sm, _keys| {
            let p_decl = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Var
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "p")
                })
                .expect("expected live pointer variable p");
            let p_ty = ast.types.canonical(ast.decls.get(p_decl).ty().expect("p type"));
            let pointee = match ast.types.view(p_ty.ty()) {
                TypeView::Pointer(inner) => ast.types.canonical(inner),
                other => panic!("expected Pointer type on p, got {other:?}"),
            };
            let x = match ast.types.view(pointee.ty()) {
                TypeView::Record(decl) => decl,
                other => panic!("expected Record pointee on p, got {other:?}"),
            };
            assert_eq!(
                ast.decls.subst_failed(x),
                Some(SubstFailedKind::ClassPartialAmbiguity),
                "AmbCls<int, int> named by live pointer p must carry ClassPartialAmbiguity"
            );
            assert!(
                !ast.in_failed_substitution(x),
                "kind 4 is outside in_failed_substitution (live incomplete type, not dead)"
            );
            let ty = ast.decls.get(x).ty().expect("kind 4 record type");
            assert!(
                matches!(ast.types.view(ty.ty()), TypeView::Record(decl) if decl == x),
                "expected Record(x), got {:?}",
                ast.types.view(ty.ty())
            );
            assert!(!is_error_type(ast, ty.ty()));
            assert_eq!(ast.definition(x), None);
            assert_eq!(ast.decls.members(x).count(), 0);
            assert_eq!(ast.decls.bases(x, &ast.lists).count(), 0);
            let (_, si) = ast.spec_info(x).expect("spec_info");
            assert!(ast.templates.specs_of(si.template).contains(&x));
            let has_desc = ast.decls.ids().any(|d| d != x && ast.decls.get(d).ctx() == Some(x));
            assert!(!has_desc, "kind 4 must have 0 descendants");
        },
    );

    // 4. Discarded pack-expansion probe shape (kind 6 closure `CXXRecord`, unmarked
    //    valid `operator()`, `FunctionTemplate`, and `ParmVar` descendants) +
    //    `OdrUses::decl_edges` vs zero `odr_use(Used)` / written-ref / subst-key refs.
    run_both(
        "kind6_pack_expansion_probe_and_odr_edges",
        "template<class... Ts> int pack_probe(Ts... xs) {\n\
           return ([&](auto a) { return a + xs; }(0) + ...);\n\
         }\n\
         int use_pack() { return pack_probe(1, 2); }\n",
        &|ast, _sm, _keys| {
            let k6_closures: Vec<DeclId> = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .filter(|&(d, k)| {
                    k == SubstFailedKind::OtherTrapped
                        && ast.decls.get(d).kind() == DeclKind::CXXRecord
                })
                .map(|(d, _)| d)
                .collect();
            assert!(!k6_closures.is_empty(), "expected discarded pack-probe OtherTrapped closure");

            let mut probe_decls: Vec<DeclId> = k6_closures.clone();
            let mut saw_method = false;
            let mut saw_fn_tmpl = false;
            let mut saw_param = false;
            for &c in &k6_closures {
                assert!(!ast.in_failed_substitution(c));
                assert!(ast.decls.get(c).ty().is_none_or(|q| !is_error_type(ast, q.ty())));
                for d in ast.decls.ids() {
                    let ctx = ast.decls.get(d).ctx();
                    if ctx == Some(c) {
                        probe_decls.push(d);
                        assert!(!ast.decls.get(d).has(DeclFlags::INVALID));
                        assert_eq!(ast.decls.subst_failed(d), None);
                        assert!(!ast.in_failed_substitution(d));
                        assert!(ast.decls.get(d).ty().is_none_or(|q| !is_error_type(ast, q.ty())));
                        match ast.decls.get(d).kind() {
                            DeclKind::CXXMethod => {
                                saw_method = true;
                                for p in ast.decls.ids() {
                                    if ast.decls.get(p).kind() == DeclKind::ParmVar
                                        && ast.decls.get(p).ctx() == Some(d)
                                    {
                                        saw_param = true;
                                        probe_decls.push(p);
                                        assert!(!ast.decls.get(p).has(DeclFlags::INVALID));
                                        assert_eq!(ast.decls.subst_failed(p), None);
                                        assert!(!ast.in_failed_substitution(p));
                                        assert!(
                                            ast.decls
                                                .get(p)
                                                .ty()
                                                .is_none_or(|q| !is_error_type(ast, q.ty()))
                                        );
                                    }
                                }
                            }
                            DeclKind::FunctionTemplate => saw_fn_tmpl = true,
                            _ => {}
                        }
                    }
                }
            }
            assert!(saw_method, "expected unmarked operator() under kind-6 probe closure");
            assert!(
                saw_fn_tmpl,
                "expected unmarked operator() FunctionTemplate under kind-6 probe closure"
            );
            assert!(saw_param, "expected unmarked ParmVar under kind-6 probe closure");

            // `OdrUses::decl_edges` may name a discarded probe declaration, while
            // `odr_use(Used)`, written-reference rows, and substitution keys name none.
            let probe_set: HashSet<DeclId> = probe_decls.iter().copied().collect();
            let in_decl_edges = ast
                .odr_uses
                .decl_edges()
                .iter()
                .any(|&(a, b)| probe_set.contains(&a) || probe_set.contains(&b));
            assert!(in_decl_edges, "expected discarded probe operator() in OdrUses::decl_edges");
            for &pd in &probe_decls {
                assert!(
                    !ast.odr_use(pd).is_some_and(|u| u.state == OdrUseState::Used),
                    "odr_use(Used) must not name discarded probe decl {pd:?}"
                );
            }
            let wr = &ast.written_refs;
            for (_, r) in wr.iter() {
                assert!(
                    r.entity.is_none_or(|d| !probe_set.contains(&d))
                        && r.found.is_none_or(|d| !probe_set.contains(&d))
                        && r.enclosing.is_none_or(|d| !probe_set.contains(&d)),
                    "written_ref must not name discarded probe decl: {r:?}"
                );
            }
            for sel in wr.token_less_selections() {
                assert!(
                    sel.entity.is_none_or(|d| !probe_set.contains(&d))
                        && sel.found.is_none_or(|d| !probe_set.contains(&d))
                        && sel.holder.is_none_or(|d| !probe_set.contains(&d))
                        && sel.spec.is_none_or(|d| !probe_set.contains(&d)),
                    "token_less_selection must not name discarded probe decl: {sel:?}"
                );
            }
            for (kid, k) in wr.subst_keys() {
                assert!(
                    !probe_set.contains(&k.template),
                    "subst_key {kid:?} template must not name discarded probe decl"
                );
                for r in wr.subst_rows(kid) {
                    assert!(
                        r.entity.is_none_or(|d| !probe_set.contains(&d))
                            && r.found.is_none_or(|d| !probe_set.contains(&d)),
                        "subst_row must not name discarded probe decl: {r:?}"
                    );
                }
            }
        },
    );

    // 5. Discarded pack-expansion probe inside a failed signature: its closure
    //    and descendants reach the failed kind-1 specialization on the chain,
    //    so `in_failed_substitution == true` for all of them.
    run_both(
        "pack_probe_inside_failed_signature",
        "template<class... Ts>\n\
         auto fail_pack(Ts... xs) -> decltype(([](Ts a) { return a; }(xs) + ...), (xs.nope(), ...));\n\
         int fail_pack(...) { return 0; }\n\
         int use_fail_pack() { return fail_pack(1, 2); }\n",
        &|ast, _sm, _keys| {
            let fn_spec = ast
                .decls
                .subst_failed_decls()
                .into_iter()
                .find(|&(_, k)| k == SubstFailedKind::FunctionSignature)
                .map(|(d, _)| d)
                .expect("expected failed FunctionSignature spec");
            let closures: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.closure_owner(d) == Some(fn_spec)
                })
                .collect();
            assert!(!closures.is_empty(), "expected closure(s) owned by failed signature");
            for &c in &closures {
                assert!(ast.in_failed_substitution(c));
                for m in ast.decls.members(c) {
                    assert!(ast.in_failed_substitution(m));
                }
            }
        },
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "table of all non-error source candidates")]
fn hunt_non_error_sources_all_candidates() {
    let cases: &[(&str, &str, &[&str], &str, usize)] = &[
        // 1. RequiresExpr / ConceptSpecializationExpr evaluating false and staying reachable.
        (
            "hunt1_requires_false",
            "template<class A, class B> concept SameAs = __is_same(A, B);\n\
             template<class T> concept HasFoo = requires(T x) { x.foo(); };\n\
             template<class T> concept HasType = requires { typename T::nope; };\n\
             template<class T> concept NestedReq = requires(T x) { requires sizeof(T) > 100; };\n\
             template<class T> concept CompoundRet = requires(T x) { { x.foo() } -> SameAs<int>; };\n\
             template<class T> concept CompoundRetTypeMismatch = requires(T x) { { x + 1 } -> SameAs<double>; };\n\
             static_assert(!HasFoo<int>);\n\
             static_assert(!HasType<int>);\n\
             static_assert(!NestedReq<int>);\n\
             static_assert(!CompoundRet<int>);\n\
             static_assert(!CompoundRetTypeMismatch<int>);\n\
             constexpr bool direct_req_false = requires(int x) { { x + 1 } -> SameAs<double>; };\n\
             static_assert(!direct_req_false);\n",
            TARGET_AARCH64,
            "cpp",
            2,
        ),
        // 2. Failed trial containing a lambda, local class, or default argument.
        (
            "hunt2_lambda_local_default",
            "template<class T> concept C1 = requires(T x) { [](auto a) -> decltype(a.nope()) { return 0; }(x); };\n\
             template<class T> constexpr bool c2_fn() {\n\
               return requires(T x) { ({ struct L { int m; }; L{x.nope()}; }); };\n\
             }\n\
             static_assert(!C1<int>);\n\
             static_assert(!c2_fn<int>());\n\
             template<class T, int N = sizeof(decltype(T::nope))> int sf(T);\n\
             int sf(...);\n\
             int r = sf(1);\n",
            TARGET_AARCH64,
            "cpp",
            3,
        ),
        // 3. Alias template, variable template, class template partial spec SFINAE + ambiguity.
        (
            "hunt3_alias_var_partial",
            "template<class T> using AliasT = decltype(T::nope());\n\
             template<class T> concept HasAlias = requires { typename AliasT<T>; };\n\
             static_assert(!HasAlias<int>);\n\
             template<class T, class = void> struct Partial { static constexpr int v = 1; };\n\
             template<class T> struct Partial<T, decltype((void)T::nope())> { static constexpr int v = 2; };\n\
             static_assert(Partial<int>::v == 1);\n\
             template<class T, class = void> constexpr int VarT = 1;\n\
             template<class T> constexpr int VarT<T, decltype((void)T::nope())> = 2;\n\
             static_assert(VarT<int> == 1);\n\
             template<class T, class U> struct AmbCls { static constexpr int v = 0; };\n\
             template<class T> struct AmbCls<T, int> { static constexpr int v = 1; };\n\
             template<class U> struct AmbCls<int, U> { static constexpr int v = 2; };\n\
             template<class T> concept HasAmbCls = requires { sizeof(AmbCls<T, int>); };\n\
             static_assert(!HasAmbCls<int>);\n\
             template<class T, class U> constexpr int AmbVar = 0;\n\
             template<class T> constexpr int AmbVar<T, int> = 1;\n\
             template<class U> constexpr int AmbVar<int, U> = 2;\n\
             template<class T> concept HasAmbVar = requires { AmbVar<T, int>; };\n\
             static_assert(!HasAmbVar<int>);\n",
            TARGET_AARCH64,
            "cpp",
            1,
        ),
        // 4. Default template arguments failing SFINAE.
        (
            "hunt4_default_targ",
            "template<class T, class = decltype(T::nope())> int f(T) { return 1; }\n\
             int f(...) { return 2; }\n\
             int x = f(42);\n",
            TARGET_AARCH64,
            "cpp",
            0,
        ),
        // 5. noexcept(expr) in function type & explicit(expr) failing in a trial.
        (
            "hunt5_noexcept_explicit",
            "template<class T> auto g(T x) -> void(*)(int) noexcept(T::nope());\n\
             void g(...);\n\
             void test_noexcept() { int a = 0; g(a); }\n\
             struct S {\n\
               template<class T> explicit(T::nope()) S(T);\n\
               S(...);\n\
             };\n\
             S s(1);\n\
             struct S2 {\n\
               template<class T> explicit(static_cast<bool>(T().nope())) S2(T);\n\
               S2(...);\n\
             };\n\
             S2 s2 = 1;\n",
            TARGET_AARCH64,
            "cpp",
            1,
        ),
        // 6. Failed CTAD guide.
        (
            "hunt6_ctad",
            "template<class T> struct Box { T v; Box(T x) : v(x) {} };\n\
             template<class T> Box(T x) -> Box<decltype(x.nope())>;\n\
             Box b(42);\n",
            TARGET_AARCH64,
            "cpp",
            1,
        ),
        // 7. Member template of a class template specialization.
        (
            "hunt7_member_template",
            "template<class C> struct Host {\n\
               template<class T> auto m(T x) -> decltype(x.nope());\n\
               int m(...) { return 1; }\n\
             };\n\
             int use() { Host<int> h; return h.m(42); }\n",
            TARGET_AARCH64,
            "cpp",
            1,
        ),
        // 8. decltype of failed expr in SFINAE'd type.
        (
            "hunt8_decltype_sfinae",
            "template<class T> struct Wrap { using type = T; };\n\
             template<class T> Wrap<decltype(T::nope() + 1)> f(T);\n\
             int f(...) { return 0; }\n\
             int r = f(1);\n",
            TARGET_AARCH64,
            "cpp",
            0,
        ),
        // 9. False type-trait probes.
        (
            "hunt9_type_traits",
            "struct NoCopy { NoCopy(const NoCopy&) = delete; };\n\
             struct F { void operator()(int); };\n\
             static_assert(!__is_constructible(int, int*));\n\
             static_assert(!__is_constructible(NoCopy, const NoCopy&));\n\
             static_assert(!__is_nothrow_constructible(int, int*));\n\
             static_assert(!__is_assignable(int&, int*));\n\
             static_assert(!__is_convertible(int*, int));\n\
             static_assert(!__is_invocable(F, int*));\n",
            TARGET_AARCH64,
            "cpp",
            6,
        ),
        // 10. Discarded if constexpr branch & discarded statement in generic lambda.
        (
            "hunt10_if_constexpr",
            "template<class T> int f(T x) {\n\
               if constexpr (__is_same(T, double)) {\n\
                 return x.nope();\n\
               } else {\n\
                 return 1;\n\
               }\n\
             }\n\
             int use() {\n\
               auto lam = [](auto x) {\n\
                 if constexpr (sizeof(x) > 100) { return x.nope(); }\n\
                 else { return 2; }\n\
               };\n\
               return f(1) + lam(1);\n\
             }\n",
            TARGET_AARCH64,
            "cpp",
            0,
        ),
        // 11. Immediate-escalating expression (consteval / if consteval / SFINAE).
        (
            "hunt11_consteval",
            "consteval int ce(int x) { return x + 1; }\n\
             template<class T> constexpr int wrap(T x) {\n\
               if consteval { return ce(x); }\n\
               else { return x; }\n\
             }\n\
             template<class T> auto try_ce(T x) -> decltype(ce(x.nope()));\n\
             int try_ce(...) { return 0; }\n\
             static_assert(wrap(3) == 4);\n\
             int r = wrap(3) + try_ce(1);\n",
            &["-std=c++23", "--target=aarch64-unknown-linux-gnu"],
            "cpp",
            1,
        ),
        // 13. C mode (_Generic unselected association).
        (
            "hunt13_c_generic",
            "struct S { int x; };\n\
             int f(int a) {\n\
               return _Generic((a), int: a + 1, struct S: 0, default: -1);\n\
             }\n",
            &["-std=c17", "-x", "c", "--target=aarch64-unknown-linux-gnu"],
            "c",
            0,
        ),
    ];

    for &(label, src, extra, ext, min_rec) in cases {
        check_clean_both_key_modes(label, src, extra, ext, min_rec);
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "tests PCH snapshot, real PCH consumer, and module image")]
fn hunt_pch_snapshot_and_module_image() {
    // 12a. PCH snapshot: in-memory Ast snapshot round-trip + real .pch producer/consumer.
    {
        let dir = scratch("hunt12_pch");
        let hdr = "\
#pragma once
template<class T> auto end(T &x) -> decltype(x.end());
template<class T> T *end(T (&x)[2]) { return x + 2; }
template<class T> concept HasFoo = requires(T x) { x.foo(); };
static_assert(!HasFoo<int>);
struct HasX { int x; };
template<class T> constexpr auto nested_req() {
  return [](auto a) { return [](auto b) { return requires { a.x; b.x; }; }; };
}
";
        let main = "\
static_assert(!nested_req<int>()(0)(HasX{}));
static_assert(nested_req<int>()(HasX{})(HasX{}));
int *use_pch(int (&a)[2]) { return end(a); }
";
        std::fs::write(dir.join("h.h"), hdr).unwrap();
        std::fs::write(dir.join("m.cpp"), main).unwrap();

        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-include",
                dir.join("h.h").to_str().unwrap(),
                dir.join("m.cpp").to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| {
                let bytes = kiln_snap::to_bytes(fe.ast);
                let restored: Ast = kiln_snap::from_bytes(&bytes).expect("Ast snapshot decode");
                audit_ast(&restored, fe.sm)
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
            let rep = r.value.unwrap();
            assert!(rep.total_recovery_exprs >= 2);
            assert_contract_clean(&format!("pch_snap[keys={keys}]"), &rep);
        }

        let (code, _, err) = kiln(
            &dir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(code, 0, "PCH build failed:\n{err}");
        let (code, out, err) = kiln(
            &dir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fsyntax-only",
                "-fkiln-pch-snapshot=check",
                "-fdump-ast=all-files",
                "-include-pch",
                "h.pch",
                "m.cpp",
            ],
        );
        assert_eq!(code, 0, "PCH consumer check failed:\n{err}");
        assert!(err.contains("snapshot-timing: restore"), "PCH did not restore:\n{err}");
        assert!(
            !out.contains("RecoveryExpr"),
            "PCH consumer AST dump must not contain reachable RecoveryExpr:\n{out}"
        );
    }

    // 12b. C++20 module image carrying SFINAE templates, concepts, and member templates.
    {
        let dir = scratch("hunt12_module");
        let mod_src = "\
export module err_reach;
export template<class T> auto end(T &x) -> decltype(x.end());
export template<class T> T *end(T (&x)[2]) { return x + 2; }
export template<class T> concept HasFoo = requires(T x) { x.foo(); };
export template<class T> struct Host {
  template<class U> auto m(U x) -> decltype(x.nope());
  int m(...) { return 1; }
};
export struct HasX { int x; };
export template<class T> constexpr auto nested_req() {
  return [](auto a) { return [](auto b) { return requires { a.x; b.x; }; }; };
}
";
        let use_src = "\
import err_reach;
static_assert(!HasFoo<int>);
static_assert(!nested_req<int>()(0)(HasX{}));
static_assert(nested_req<int>()(HasX{})(HasX{}));
int *use_mod(int (&a)[2]) { Host<int> h; (void)h.m(1); return end(a); }
";
        std::fs::write(dir.join("err_reach.cppm"), mod_src).unwrap();
        std::fs::write(dir.join("use.cpp"), use_src).unwrap();
        let pcm = dir.join("err_reach.pcm");
        let pcm_str = pcm.to_str().unwrap();
        let (code, _, err) = kiln(
            &dir,
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "err_reach.cppm",
                "-o",
                pcm_str,
            ],
        );
        assert_eq!(code, 0, "module precompile failed:\n{err}");
        let mod_file = format!("-fmodule-file=err_reach={pcm_str}");
        let use_cpp = dir.join("use.cpp");
        for keys in [false, true] {
            let cl: Vec<String> = [
                "-fsyntax-only",
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                "-fkiln-bmi-image",
                &mod_file,
                use_cpp.to_str().unwrap(),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            opts.odr_uses = true;
            let r = run_front_end("kiln++", &cl, opts, |fe| audit_ast(fe.ast, fe.sm)).unwrap();
            assert_eq!(r.errors, 0, "{:?}", r.first_error);
            assert_eq!(r.unit_end, UnitEnd::Complete);
            let rep = r.value.unwrap();
            assert!(rep.total_recovery_exprs >= 2);
            assert_contract_clean(&format!("module[keys={keys}]"), &rep);
        }
    }
}

/// Repro and variants for `PatternNode::ExprRow` / `ExprType` during partial
/// substitution of a `requires`-expression in templates and generic lambdas.
///
/// With `-fkiln-written-ref-keys` on (`subst_keys_on()`), `Substituter::expr`
/// propagates `PatternNode::ExprRow` / `ExprType` on rebuilt dependent nodes
/// inside templates; error-marked expressions (`is_err_expr(r)`) from failed
/// SFINAE/constraint trials must not be registered while satisfied
/// instantiations continue to receive their further pattern nodes and
/// unchanged substitution-key accounting.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers requirement kinds and template/lambda/concept forms"
)]
fn pattern_node_error_expr_repro_and_variants() {
    let src = "\
template<typename T> struct S { using type = typename T::type; };
struct HasType { using type = int; };
struct HasX { int x; };
template<class T> concept Small = sizeof(T) <= 4;

// 1. Nested generic lambda: simple, compound, type, and nested requirements;
//    both failing and satisfied instantiations of the same pattern.
template<typename T> constexpr auto nested_simple() {
  return [](auto a) { return [](auto b) { return requires { a.x; b.x; typename S<T>::type; }; }; };
}
static_assert(!nested_simple<int>()(0)(HasX{}));
static_assert(!nested_simple<int>()(HasX{})(0));
static_assert(nested_simple<HasType>()(HasX{})(HasX{}));

template<typename T> constexpr auto nested_compound() {
  return [](auto a) { return [](auto b) { return requires { { a.x } -> Small; { b.x } -> Small; }; }; };
}
static_assert(!nested_compound<int>()(0)(HasX{}));
static_assert(nested_compound<int>()(HasX{})(HasX{}));

template<typename T> constexpr auto nested_type_req() {
  return [](auto a) { return [](auto b) { return requires { typename decltype(a)::type; typename decltype(b)::type; }; }; };
}
static_assert(!nested_type_req<int>()(0)(HasType{}));
static_assert(nested_type_req<int>()(HasType{})(HasType{}));

template<typename T> constexpr auto nested_nested_req() {
  return [](auto a) { return [](auto b) { return requires { requires (sizeof(a.x) <= 4); requires (sizeof(b.x) <= 4); }; }; };
}
static_assert(!nested_nested_req<int>()(0)(HasX{}));
static_assert(nested_nested_req<int>()(HasX{})(HasX{}));

struct NoConv {};
struct Incomplete;
template<typename T> constexpr auto nested_expr_type_cast() {
  return [](auto a) {
    return [](auto b) {
      return requires {
        static_cast<T>(a);
        (T)a;
        sizeof(T);
        b.x;
      };
    };
  };
}
static_assert(!nested_expr_type_cast<int>()(NoConv{})(HasX{}));
static_assert(!nested_expr_type_cast<Incomplete>()(0)(HasX{}));
static_assert(nested_expr_type_cast<int>()(1)(HasX{}));

// 2. Plain generic lambda inside function template (failing + satisfied).
template<typename T> constexpr auto plain_generic() {
  return [](auto u) { return requires { u.x; { u.x } -> Small; typename S<T>::type; }; };
}
static_assert(!plain_generic<int>()(0));
static_assert(plain_generic<HasType>()(HasX{}));

// 3. Direct function template (failing + satisfied).
template<typename T> constexpr bool fn_tmpl(T u) {
  return requires { u.x; { u.x } -> Small; requires sizeof(T) <= 8; };
}
static_assert(!fn_tmpl(0));
static_assert(fn_tmpl(HasX{}));

// 4. Concept (failing + satisfied).
template<typename T> concept HasSmallX = requires(T u) {
  u.x;
  { u.x } -> Small;
  typename T::type;
  requires sizeof(T) <= 8;
};
struct Good { int x; using type = int; };
static_assert(!HasSmallX<int>);
static_assert(HasSmallX<Good>);
";

    for keys in [false, true] {
        let dir = scratch("pattern_node_repro");
        let file = dir.join("t.cpp");
        std::fs::write(&file, src).unwrap();
        let cl: Vec<String> = [
            "-fsyntax-only",
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            file.to_str().unwrap(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = keys;
        opts.odr_uses = true;
        let r = run_front_end("kiln++", &cl, opts, |fe| {
            let ast = fe.ast;
            let rep = audit_ast(ast, fe.sm);
            let misses = ast.written_refs.spec_misses().len();
            let mut key_summary: Vec<_> = ast
                .written_refs
                .subst_keys()
                .map(|(_, k)| (k.kind, k.outcome, k.unaccounted()))
                .collect();
            key_summary.sort_by_key(|&(k, o, u)| (k as u8, o as u8, u));
            let non_err_expr_rows = ast
                .written_refs
                .pattern_nodes()
                .filter(|(n, _)| {
                    matches!(n, PatternNode::ExprRow(e) if !ast.exprs.get(*e).deps().contains(ExprDeps::ERROR))
                })
                .count();
            let non_err_expr_types = ast
                .written_refs
                .pattern_nodes()
                .filter(|(n, _)| {
                    matches!(n, PatternNode::ExprType(e) if !ast.exprs.get(*e).deps().contains(ExprDeps::ERROR))
                })
                .count();
            (rep, misses, key_summary, non_err_expr_rows, non_err_expr_types)
        })
        .unwrap();
        assert_eq!(r.errors, 0, "keys={keys}: {:?}", r.first_error);
        assert_eq!(r.unit_end, UnitEnd::Complete);
        let (rep, misses, key_summary, non_err_expr_rows, non_err_expr_types) = r.value.unwrap();
        assert!(rep.total_recovery_exprs >= 4, "keys={keys}: expected RecoveryExprs");
        assert_eq!(misses, 0, "keys={keys}: unexpected spec_misses");
        assert_contract_clean(&format!("pattern_node_variants[keys={keys}]"), &rep);
        if keys {
            use kiln_ast::written_refs::{SubstKind, SubstOutcome};
            assert_eq!(
                key_summary,
                vec![
                    (SubstKind::Satisfaction, SubstOutcome::Substituted, Some(0)),
                    (SubstKind::Satisfaction, SubstOutcome::Unsatisfied, Some(2)),
                ],
                "keys=true: unexpected substitution key accounting"
            );
            assert!(
                non_err_expr_rows > 0,
                "keys=true: satisfied instantiations must still get further ExprRow pattern nodes"
            );
            assert!(
                non_err_expr_types > 0,
                "keys=true: satisfied instantiations must still get further ExprType pattern nodes"
            );
        } else {
            assert!(key_summary.is_empty());
        }
    }
}

fn collect_cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_cpp_files(&path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("cpp") {
            out.push(path);
        }
    }
}

fn fnv1a_128(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    bytes.iter().fold(OFFSET, |h, &b| (h ^ u128::from(b)).wrapping_mul(PRIME))
}

/// Sweeps standalone error-free C++ conformance units with both
/// `-fkiln-written-ref-keys` off and on, checking rules (i) and (ii) and
/// optionally writing or comparing a per-unit written-reference dump manifest.
#[test]
#[ignore = "full conformance corpus error-node reachability sweep; run with RUST_MIN_STACK=33554432"]
#[allow(clippy::too_many_lines, reason = "standalone conformance corpus sweep and manifest diff")]
fn sweep_conformance_error_reachability() {
    use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
    use kiln_lex::Std;
    use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
    use kiln_sema::target::{Arch, Target};
    use kiln_source::symbol::Interner;
    use std::fmt::Write as _;
    use std::sync::Arc;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let mut files = Vec::new();
    collect_cpp_files(&root, &mut files);

    let write_manifest = std::env::var("KILN_ERR_REACH_WRITE_MANIFEST").ok();
    let compare_manifest = std::env::var("KILN_ERR_REACH_COMPARE_MANIFEST").ok();
    let mut baseline: HashMap<(String, bool), (u128, usize, usize)> = HashMap::new();
    if let Some(ref cmp_path) = compare_manifest {
        let txt = std::fs::read_to_string(cmp_path).expect("read baseline manifest");
        for line in txt.lines() {
            let mut parts = line.split('\t');
            let rel = parts.next().unwrap().to_owned();
            let keys: bool = parts.next().unwrap().parse().unwrap();
            let hash: u128 = u128::from_str_radix(parts.next().unwrap(), 16).unwrap();
            let len: usize = parts.next().unwrap().parse().unwrap();
            let pn_err: usize = parts.next().unwrap().parse().unwrap();
            baseline.insert((rel, keys), (hash, len, pn_err));
        }
    }
    let mut manifest_out = String::new();

    for keys in [false, true] {
        let mut tested = 0usize;
        let mut with_err_exprs = 0usize;
        let mut with_reach_err = 0usize;
        let mut with_reach_ty_via_failed = 0usize;
        let mut with_reach_ty_non_failed = 0usize;
        let mut with_side_hits = 0usize;
        let mut total_pn_err_entries = 0usize;
        let mut dump_diffs = Vec::new();

        for path in &files {
            let Ok(src) = std::fs::read_to_string(path) else { continue };
            let mut skip = false;
            let mut opts = ParseOptions {
                written_refs: true,
                written_ref_keys: keys,
                odr_uses: true,
                ..ParseOptions::default()
            };
            for line in src.lines().take(60) {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("//@") {
                    let rest = rest.trim();
                    if rest.starts_with("expect: compile-fail")
                        || rest.starts_with("module:")
                        || rest.starts_with("header-unit:")
                        || rest.starts_with("pch:")
                        || rest.starts_with("args:")
                    {
                        skip = true;
                        break;
                    }
                    if let Some(std_val) = rest.strip_prefix("std:") {
                        let s = std_val.trim();
                        opts.std = match s {
                            "c++98" => Std::Cxx98,
                            "c++03" => Std::Cxx03,
                            "c++11" => Std::Cxx11,
                            "c++14" => Std::Cxx14,
                            "c++17" => Std::Cxx17,
                            "c++20" => Std::Cxx20,
                            "c++23" => Std::Cxx23,
                            "c++26" | "c++2c" => Std::Cxx26,
                            _ => opts.std,
                        };
                    }
                }
            }
            if skip || src.contains("#include <") || src.contains("#include \"") {
                continue;
            }
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src).expect("location space");
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let tu = parse_tu(
                &sm,
                &interner,
                file,
                &engine,
                Target::for_arch(Arch::AArch64),
                &opts,
                ConstexprLimits::default(),
            );
            drop(engine);
            let has_error =
                sink.take().into_iter().any(|d| matches!(d.level, Level::Error | Level::Fatal));
            if has_error {
                continue;
            }
            tested += 1;
            let rep = audit_ast(&tu.ast, &sm);
            let rel = path.strip_prefix(&root).unwrap_or(path).display().to_string();
            if rep.total_error_exprs > 0 {
                with_err_exprs += 1;
            }
            if !rep.reachable_error_exprs.is_empty() {
                with_reach_err += 1;
                eprintln!("[ERR_REACH keys={keys}] {rel}: {:?}", rep.reachable_error_exprs);
            }
            if rep.reachable_error_types_via_failed > 0 {
                with_reach_ty_via_failed += 1;
            }
            if !rep.reachable_error_types_unfiltered_non_failed.is_empty()
                || !rep.reachable_error_types_filtered.is_empty()
            {
                with_reach_ty_non_failed += 1;
                eprintln!(
                    "[TY_NON_FAILED keys={keys}] {rel}: {:?} / {:?}",
                    rep.reachable_error_types_unfiltered_non_failed,
                    rep.reachable_error_types_filtered
                );
            }
            if !rep.side_table_hits.is_empty() {
                with_side_hits += 1;
                eprintln!("[SIDE keys={keys}] {rel}: {:?}", rep.side_table_hits);
            }
            if !rep.pattern_node_error_hits.is_empty() {
                total_pn_err_entries += rep.pattern_node_error_hits.len();
                eprintln!("[PN_ERR keys={keys}] {rel}: {:?}", rep.pattern_node_error_hits);
            }

            if write_manifest.is_some() || compare_manifest.is_some() {
                let dump = tu.ast.written_refs.dump(&tu.ast, &sm, Some(file));
                let hash = fnv1a_128(dump.as_bytes());
                let len = dump.len();
                let pn_err = rep.pattern_node_error_hits.len();
                if write_manifest.is_some() {
                    let _ = writeln!(manifest_out, "{rel}\t{keys}\t{hash:032x}\t{len}\t{pn_err}");
                }
                if let Some(&(b_hash, b_len, b_pn_err)) = baseline.get(&(rel.clone(), keys)) {
                    if b_hash != hash || b_len != len {
                        dump_diffs.push(format!(
                            "{rel} keys={keys}: dump changed (before len={b_len} hash={b_hash:032x}, after len={len} hash={hash:032x})"
                        ));
                    }
                    if b_pn_err != pn_err {
                        eprintln!(
                            "[PN_ERR_DELTA keys={keys}] {rel}: before={b_pn_err} after={pn_err}"
                        );
                    }
                } else if compare_manifest.is_some() {
                    dump_diffs.push(format!("{rel} keys={keys}: missing from baseline manifest"));
                }
            }
        }

        eprintln!(
            "=== SWEEP[keys={keys}] tested={tested} with_err_exprs={with_err_exprs} with_reach_err={with_reach_err} with_reach_ty_via_failed={with_reach_ty_via_failed} with_reach_ty_non_failed={with_reach_ty_non_failed} with_side_hits={with_side_hits} total_pn_err_entries={total_pn_err_entries} dump_diffs={} ===",
            dump_diffs.len()
        );
        for d in dump_diffs.iter().take(20) {
            eprintln!("  DIFF: {d}");
        }
        assert_eq!(with_reach_err, 0, "keys={keys}: reachable error exprs found");
        assert_eq!(with_reach_ty_non_failed, 0, "keys={keys}: non-failed error types found");
        assert_eq!(with_side_hits, 0, "keys={keys}: side-table hits found");
        assert_eq!(
            total_pn_err_entries, 0,
            "keys={keys}: error-expr pattern_nodes() entries found"
        );
        assert!(dump_diffs.is_empty(), "keys={keys}: written_refs dump changed!");
    }

    if let Some(ref out_path) = write_manifest {
        std::fs::write(out_path, manifest_out).expect("write baseline manifest");
    }
}
