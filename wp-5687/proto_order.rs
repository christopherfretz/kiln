//! THROWAWAY prototype: the hand-over order of variables from the Ast.
use kiln_abi::emission::{Emit, EmissionOpts};
use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, TemplLinkKind, TlsKind, VarStorage};
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use std::collections::{HashMap, HashSet};

struct W<'a> {
    ast: &'a Ast,
    em: Emit<'a>,
    held: HashSet<DeclId>,
    refv: HashMap<(DeclId, bool), Vec<DeclId>>,
    done: HashSet<DeclId>,
    exp_done: HashSet<DeclId>,
    keyed: HashSet<DeclId>,
    pt: HashSet<DeclId>,
    out: Vec<DeclId>,
    seen: HashSet<DeclId>,
}

fn is_block(k: DeclKind) -> bool {
    matches!(k, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export)
}
fn is_class(k: DeclKind) -> bool {
    matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
}

impl W<'_> {
    fn member_expl_spec(&self, m: DeclId) -> bool {
        let first = self.ast.first(m);
        self.ast.member_spec_info(first).is_some_and(|(_, x)| x.kind == SpecKind::ExplicitSpecialization)
            || self.ast.has_written_out_of_class_member_def(first)
    }
    fn var(&mut self, d: DeclId) {
        let ast = self.ast;
        if ast.decls.get(d).misc().expl_inst_directive() || ast.weakref_target(d).is_some() {
            return;
        }
        let Some(v) = ast.decls.var(d) else { return };
        let ext = (v.spec.storage() == VarStorage::Extern || ast.decls.is_single_line_linkage(d))
            && !ast.has_own_selectany(d);
        if ext && v.init.is_none() || ast.is_member_spec_declaration(d) {
            return;
        }
        if matches!(v.templ.get(), Some((TemplLinkKind::Pattern, _))) || ast.lang_c && v.init.is_none() {
            return;
        }
        let first = ast.first(d);
        if self.em.elsewhere_reason(first).is_some()
            || self.em.explicit_def_imported(first) == Some(true)
            || self.held.contains(&first)
            || self.em.owned_by_imported_unit(d)
        {
            return;
        }
        if self.seen.insert(first) {
            self.out.push(d);
        }
    }
    fn held_var(&mut self, first: DeclId) {
        let ast = self.ast;
        if !self.held.remove(&first) || ast.decls.var(first).is_none() {
            return;
        }
        let def = ast
            .redecls_of(first)
            .find(|&r| {
                let n = ast.decls.get(r);
                !n.has(DeclFlags::INVALID) && !n.has(DeclFlags::DEPENDENT_CTX) && ast.is_var_definition(r)
            })
            .or_else(|| ast.redecls_of(first).filter(|&r| r != first).find(|&r| !ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX)))
            .unwrap_or(first);
        self.var(def);
    }
    fn refs(&mut self, a: DeclId, after: bool) {
        for v in self.refv.remove(&(a, after)).unwrap_or_default() {
            self.held_var(v);
        }
    }
    fn explicit(&mut self, after: DeclId) {
        let ast = self.ast;
        let insts = ast.templates.explicit_member_insts_after(after);
        if insts.is_empty() || !self.exp_done.insert(after) {
            return;
        }
        for &m in insts {
            if ast.templates.is_late_explicit_inst(ast.first(m)) {
                continue;
            }
            if ast.decls.get(m).kind() == DeclKind::Var
                || ast.decls.get(m).kind() == DeclKind::VarTemplateSpecialization
            {
                if ast.spec_info(ast.first(m)).is_some() {
                    self.var(ast.definition(m).unwrap_or(m));
                } else if let Some(def) = ast.redecls_of(m).find(|&r| ast.is_var_definition(r)) {
                    self.var(def);
                }
                continue;
            }
            let Some(def) = ast.definition(m) else { continue };
            if is_class(ast.decls.get(def).kind()) {
                self.class(def, Some(ast.first(m)));
            }
        }
    }
    fn class(&mut self, d: DeclId, root: Option<DeclId>) {
        let ast = self.ast;
        if ast.decls.get(d).has(DeclFlags::INVALID) {
            return;
        }
        let explicit = self.em.class_explicit_inst_kind(ast.first(d))
            == Some(SpecKind::ExplicitInstantiationDefinition);
        for m in ast.decls.members(d).collect::<Vec<_>>() {
            let n = ast.decls.get(m);
            if n.has(DeclFlags::INVALID) || n.has(DeclFlags::DEPENDENT_CTX) {
                continue;
            }
            let em = explicit || root.is_some() && self.em.is_explicit_inst_definition(ast.first(m));
            if em
                && (self.member_expl_spec(m)
                    || n.misc().friend() != FriendKind::None
                    || self.keyed.contains(&ast.first(m)))
            {
                continue;
            }
            if ast.decls.var(m).is_some() && !matches!(n.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization) {
                continue;
            }
            match n.kind() {
                DeclKind::Var if em && !ast.is_var_definition(m) => {
                    if let Some(def) =
                        ast.redecls_of(m).find(|&r| r != ast.first(m) && ast.is_var_definition(r))
                    {
                        self.var(def);
                    }
                }
                DeclKind::Var if ast.is_var_definition(m) => self.var(m),
                k if is_class(k) => self.class(m, root),
                _ => {}
            }
        }
    }
    fn listed_class(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(d);
        is_class(n.kind())
            && !n.has(DeclFlags::INVALID)
            && !n.has(DeclFlags::DEPENDENT_CTX)
            && !ast.templates.is_moved_class_inst(ast.first(d))
            && ast
                .spec_info(ast.first(d))
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitInstantiationDefinition)
    }
    fn expl_member_def(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if self.keyed.contains(&ast.first(d)) {
            return true;
        }
        let Some(sem) = ast.decls.get(d).ctx() else { return false };
        if !is_class(ast.decls.get(sem).kind())
            || ast.decls.lexical_ctx(d) == Some(sem)
            || ast.instantiated_from(ast.first(d)).is_none()
            || self.member_expl_spec(d)
        {
            return false;
        }
        self.em.class_explicit_inst_kind(ast.first(sem))
            == Some(SpecKind::ExplicitInstantiationDefinition)
    }
    fn parse_time(&mut self, ctx: DeclId, depth: usize) {
        let ast = self.ast;
        if depth > 256 {
            return;
        }
        self.refs(ctx, true);
        for d in ast.decls.members(ctx).collect::<Vec<_>>() {
            self.refs(d, false);
            let n = ast.decls.get(d);
            if is_block(n.kind()) && !n.has(DeclFlags::INVALID) {
                self.parse_time(d, depth + 1);
            } else if !self.pt.contains(&d) && self.listed_class(d) {
                self.pt.insert(d);
                self.class(d, None);
            }
            self.explicit(d);
            self.refs(d, true);
        }
    }
    fn members(&mut self, ctx: DeclId) {
        let ast = self.ast;
        if ctx == ast.tu {
            self.explicit(ctx);
        }
        self.refs(ctx, true);
        for d in ast.decls.members(ctx).collect::<Vec<_>>() {
            self.refs(d, false);
            if !ast.templates.is_late_explicit_inst(ast.first(d)) {
                self.member(d);
            }
            self.explicit(d);
            self.refs(d, true);
        }
    }
    fn member(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if n.has(DeclFlags::INVALID) || n.has(DeclFlags::DEPENDENT_CTX) || self.em.is_templated(d) {
            return;
        }
        match n.kind() {
            k if is_block(k) => {
                if n.ctx() == Some(ast.tu) || ast.decls.lexical_ctx(d) == Some(ast.tu) {
                    self.parse_time(d, 0);
                }
                self.members(d);
            }
            DeclKind::Var if self.expl_member_def(d) => {}
            DeclKind::Var | DeclKind::VarTemplateSpecialization => self.var(d),
            k if is_class(k) => {
                if !ast.templates.is_moved_class_inst(ast.first(d)) && !self.pt.contains(&d) {
                    self.class(d, None);
                }
            }
            _ => {}
        }
    }
}

/// The variables of the unit in hand-over order (their definitions).
pub(crate) fn order(ast: &Ast, c: bool, compat: u32) -> Vec<(DeclId, char)> {
    let t = &ast.templates;
    let mut w = W {
        ast,
        em: Emit::new(ast, EmissionOpts { c, gnu89_inline: false, clang_compat: compat }),
        held: t.end_of_tu_defs().iter().chain(t.ref_var_insts().iter().map(|(_, _, v)| v)).map(|&d| ast.first(d)).collect(),
        refv: HashMap::new(),
        done: HashSet::new(),
        exp_done: HashSet::new(),
        keyed: t.explicit_member_insts_all().map(|m| ast.first(m)).collect(),
        pt: HashSet::new(),
        out: Vec::new(),
        seen: HashSet::new(),
    };
    let _ = &w.done;
    for &(a, after, v) in t.ref_var_insts() {
        w.refv.entry((a, after)).or_default().push(ast.first(v));
    }
    w.members(ast.tu);
    for (_, _, v) in t.ref_var_insts() {
        w.held_var(ast.first(*v));
    }
    for &m in t.late_explicit_insts() {
        w.var(m);
    }
    for &d in t.end_of_tu_defs() {
        w.held_var(ast.first(d));
    }
    let out = std::mem::take(&mut w.out);
    out.into_iter()
        .map(|d| {
            let first = ast.first(d);
            let internal = kiln_abi::mangle::is_internal_symbol(ast, d);
            let tls = ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.tls() != TlsKind::None));
            let k = if tls {
                'T'
            } else if w.em.var_instantiation_linkage(first).is_some()
                || w.em.var_is_inline(d) && !internal
                || !internal && ast.is_selectany(d)
            {
                'U'
            } else {
                'O'
            };
            (d, k)
        })
        .collect()
}
