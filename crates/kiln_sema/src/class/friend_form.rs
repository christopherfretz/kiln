//! A friend's written form (spec/ast.md §23; WP-3164): the rows Sema
//! writes when it declares a friend, and the parts of its friend
//! matching it reads back from them.

use kiln_ast::decl::{DeclKind, FnStorage, FriendTarget};
use kiln_ast::friend_form::{
    FriendDeclSpecBits, FriendDeclSpecLocs, FriendForm, FriendFormFlags, FriendFormKind,
};
use kiln_ast::ids::{ListId, TemplateParamListId};
use kiln_ast::names::DeclName;
use kiln_ast::types::{Nns, TypeFlags};
use kiln_ast::{DeclId, NnsId, QualType};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator};
use crate::overload::redecl::NewFn;

/// Function-relevant decl-specifiers written on a friend declaration and their
/// token locations (spec/ast.md §23.2; WP-3732).
pub(crate) fn friend_decl_specs(ds: &DeclSpec) -> (FriendDeclSpecBits, FriendDeclSpecLocs) {
    let mut bits = FriendDeclSpecBits::NONE;
    let mut locs = FriendDeclSpecLocs::NONE;
    if let Some(l) = ds.constexpr {
        bits |= FriendDeclSpecBits::CONSTEXPR;
        locs.constexpr_loc = l;
    }
    if let Some(l) = ds.consteval {
        bits |= FriendDeclSpecBits::CONSTEVAL;
        locs.consteval_loc = l;
    }
    if let Some(l) = ds.inline {
        bits |= FriendDeclSpecBits::INLINE;
        locs.inline_loc = l;
    }
    (bits, locs)
}

impl Sema<'_, '_> {
    /// `[dcl.constinit]/1`: `constinit` is ill-formed on functions and friend
    /// functions (clang `err_constinit_non_variable`; WP-3732).
    pub(crate) fn check_friend_constinit(&mut self, ds: &DeclSpec) {
        if let Some(l) = ds.constinit {
            self.error(kiln_diag::DiagId::sema_constinit_non_var, l);
        }
    }

    /// The row of a friend of kind `kind` written with decl-specifiers `ds`
    /// and declarator `d` naming `name`: its decl-specifiers, qualifier as
    /// written, template-id's arguments as written and trailing
    /// requires-clause, plus the token locations for any recorded specifiers.
    pub(crate) fn friend_form_of(
        &mut self,
        kind: FriendFormKind,
        ds: &DeclSpec,
        d: &Declarator,
        name: DeclName,
    ) -> (FriendForm, FriendDeclSpecLocs) {
        let mut r = FriendForm::new(kind, name, d.name_loc());
        let (specs, spec_locs) = friend_decl_specs(ds);
        r.specs = specs;
        if let Some(n) = d.qualifier_nns {
            r.qualifier = Some(n);
            r.qualifier_loc = if d.id_qual.is_valid() { d.id_qual } else { d.loc };
            if d.global_qualifier || matches!(self.nns_first(n), Nns::Global) {
                r.flags |= FriendFormFlags::GLOBAL;
            }
        }
        if d.template_kw {
            r.flags |= FriendFormFlags::TEMPLATE_KW;
        }
        if let Some(sid) = &d.spec_id {
            r.args = Some(self.resolved_written_arg_list(&sid.args));
        }
        r.requires = d.trailing_requires;
        (r, spec_locs)
    }

    /// Whether nested-name-specifier `n` begins with `::`.
    pub(crate) fn nns_is_global_first(&self, n: NnsId) -> bool {
        matches!(self.nns_first(n), Nns::Global)
    }

    /// The first (outermost) component of nested-name-specifier `n`.
    fn nns_first(&self, n: NnsId) -> Nns {
        let mut cur = n;
        for _ in 0..64 {
            let v = self.ast.types.nns_view(cur);
            let prefix = match v {
                Nns::Identifier { prefix, .. }
                | Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Type { prefix, .. } => prefix,
                _ => None,
            };
            match prefix {
                Some(p) => cur = p,
                None => return v,
            }
        }
        self.ast.types.nns_view(cur)
    }

    /// The friend's own template-heads, outermost first, as a row list.
    pub(crate) fn friend_heads_list(&mut self, heads: &[TemplateParamListId]) -> ListId {
        self.record_friend_head_refs_for(heads);
        self.ast.lists.push(heads)
    }

    /// Records `row` (and its specifier token locations when `row.specs` is
    /// non-empty) for `FriendDecl` `fd` (spec/ast.md §23.1): the friend's
    /// `-Wunsupported-friend` flag is added. A friend an instantiation
    /// declares in a class that is not a pattern gets one only while it is
    /// still matched per specialization (a fully instantiated friend's target
    /// is the entity).
    pub(crate) fn record_friend_form(
        &mut self,
        fd: DeclId,
        mut row: FriendForm,
        spec_locs: FriendDeclSpecLocs,
    ) {
        if std::mem::take(&mut self.pending_unsupported_friend) {
            row.flags |= FriendFormFlags::UNSUPPORTED;
        }
        // A friend of a class an instantiation made (not itself a
        // pattern) is fully instantiated unless still dependent.
        if !self.inst.stack.is_empty()
            && !row.flags.contains(FriendFormFlags::DEPENDENT)
            && !self.ast.decls.get(fd).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
        {
            return;
        }
        if self.ast.decls.set_friend_form(fd, row).is_ok() && !row.specs.is_empty() {
            let _ = self.ast.decls.set_friend_spec_locs(fd, spec_locs);
        }
    }

    /// A copy of the row (and specifier locations, if any) of pattern friend
    /// `pattern` for its instantiation `fd`, which is still matched per
    /// specialization, with the substituted qualifier `nns` (spec/ast.md
    /// §23.1).
    pub(crate) fn record_instantiated_friend_form(
        &mut self,
        pattern: DeclId,
        fd: DeclId,
        nns: Option<NnsId>,
    ) {
        let binding = self.ast.friend_binding(pattern);
        self.write_friend_binding(fd, kiln_ast::FriendBinding { introduces: false, ..binding });
        let Some(mut row) = self.ast.decls.friend_form_row(pattern).copied() else { return };
        if nns.is_some() {
            row.qualifier = nns;
        }
        row.flags |= FriendFormFlags::DEPENDENT;
        if self.ast.decls.set_friend_form(fd, row).is_ok()
            && !row.specs.is_empty()
            && let Some(locs) = self.ast.decls.friend_spec_locs(pattern)
        {
            let _ = self.ast.decls.set_friend_spec_locs(fd, locs);
        }
    }

    /// The specifier token locations of the pattern `FriendDecl` owning
    /// qualified friend function `f` (`Sema::friend_fn_decls`), if any.
    pub(crate) fn friend_form_spec_locs(&self, f: DeclId) -> Option<FriendDeclSpecLocs> {
        let fd = *self.friend_fn_decls.get(&f)?;
        self.ast.decls.friend_spec_locs(fd)
    }

    /// The candidate and definition lookup set of a qualified friend
    /// function matched per specialization (spec/ast.md §23.3). The
    /// candidate is the function (a
    /// function template when `head.is_some()`) named `name` in the class or
    /// namespace its non-dependent qualifier names, or in the primary
    /// pattern of the class template a dependent qualifier names a
    /// specialization of; among several, the one corresponding to `f`
    /// (matching signature, template head, and constraints, in
    /// first-declaration order for namespace qualifiers).
    pub(crate) fn friend_fn_candidate(
        &mut self,
        f: DeclId,
        d: &Declarator,
        name: DeclName,
        ty: QualType,
        head: Option<TemplateParamListId>,
    ) -> (Option<DeclId>, Option<ListId>) {
        let template = head.is_some();
        let dependent = d
            .qualifier_nns
            .is_some_and(|n| self.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT));
        let Some(raw) = self.friend_fn_lookup(d, name, dependent) else {
            return (None, None);
        };
        let found = self.friend_function_found(&raw);
        let cands: Vec<DeclId> = raw
            .into_iter()
            .filter(|&x| dependent || self.kind_of(x) != DeclKind::UsingShadow)
            .map(|x| self.ast.strip_shadow(x))
            .filter(|&x| {
                let k = self.kind_of(x);
                if template { k == DeclKind::FunctionTemplate } else { k.is_function() }
            })
            .collect();
        let candidate = self.pick_friend_fn_candidate(f, d, ty, head, dependent, &cands);
        (candidate, Some(found))
    }

    fn friend_fn_lookup(
        &self,
        d: &Declarator,
        name: DeclName,
        dependent: bool,
    ) -> Option<Vec<DeclId>> {
        Some(if dependent {
            let (tmpl, _, path) = self.member_friend_shape(d.qualifier_nns?)?;
            self.friend_primary_pattern_lookup(tmpl, &path, name)?
        } else {
            let q = d.qualifier?;
            let ctx = if self.kind_of(q) == DeclKind::CXXRecord {
                self.ast.definition(q).unwrap_or(q)
            } else {
                q
            };
            self.lookup_in_dn(ctx, name, crate::lookup::LookupKind::Ordinary).found
        })
    }

    /// Declarations a friend name finds in the qualifier template's
    /// primary pattern, when that pattern and any nested class are known.
    pub(crate) fn friend_primary_pattern_lookup(
        &self,
        template: DeclId,
        path: &[Symbol],
        name: DeclName,
    ) -> Option<Vec<DeclId>> {
        let mut class = self.ast.definition(self.pattern_of(template)?)?;
        for &sym in path {
            let found = self.lookup_in(class, sym, crate::lookup::LookupKind::All).decls;
            let inner = found.into_iter().find(|&x| self.kind_of(x) == DeclKind::CXXRecord)?;
            class = self.ast.definition(inner)?;
        }
        Some(self.ast.lookup_local(class, name).iter().collect())
    }

    fn pick_friend_fn_candidate(
        &mut self,
        f: DeclId,
        d: &Declarator,
        ty: QualType,
        head: Option<TemplateParamListId>,
        dependent: bool,
        cands: &[DeclId],
    ) -> Option<DeclId> {
        let template = head.is_some();
        let pick = match cands {
            [] => return None,
            [one] => *one,
            _ => {
                let is_static = self.kind_of(f) == DeclKind::CXXMethod
                    && self
                        .ast
                        .decls
                        .function(f)
                        .is_some_and(|fi| fi.spec.storage() == FnStorage::Static);
                let base_new = NewFn {
                    ty,
                    is_static,
                    head,
                    requires: d.trailing_requires,
                    enable_if: self.enable_if_list_of(f),
                    member_using: false,
                    pass_object_size: !self.ast.pass_object_size_params(f).is_empty(),
                    explicit_object: self.has_explicit_object(f),
                };
                let ns_qual = !dependent
                    && d.qualifier.is_some_and(|q| {
                        matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit)
                    });
                let mut shifted_cache: Option<(u16, Option<NewFn>)> = None;
                let mut matched = Vec::new();
                for &x in cands {
                    let (xp, old_head) = if template {
                        let p = self.pattern_of(x).unwrap_or(x);
                        let h = self.ast.template_info(x).map(|i| i.params);
                        (p, h)
                    } else {
                        (x, None)
                    };
                    let target_depth =
                        old_head.map_or(0, |h| self.ast.templates.param_list(h).depth);
                    let new_fn = match shifted_cache {
                        Some((d, cached)) if d == target_depth => cached,
                        _ => {
                            let s = self.friend_fn_new_at_depth(f, base_new, target_depth);
                            shifted_cache = Some((target_depth, s));
                            s
                        }
                    };
                    if let Some(new_fn) = new_fn
                        && self.fn_corresponds(xp, old_head, new_fn)
                    {
                        matched.push(x);
                        if ns_qual {
                            break;
                        }
                    }
                }
                match matched.as_slice() {
                    [first] => *first,
                    _ => return None,
                }
            }
        };
        Some(self.ast.first(pick))
    }

    /// The first declarations of function entities found before signature
    /// matching, in ascending `DeclId` order, including templates and
    /// using-declaration targets.
    pub(crate) fn friend_function_found(&mut self, raw: &[DeclId]) -> ListId {
        let mut found = raw
            .iter()
            .map(|&d| self.ast.strip_shadow(d))
            .filter(|&d| {
                let kind = self.kind_of(d);
                (kind.is_function() || kind == DeclKind::FunctionTemplate)
                    && !self.is_dependent_friend_fn(d)
            })
            .map(|d| self.ast.first(d))
            .collect::<Vec<_>>();
        found.sort_unstable();
        found.dedup();
        self.ast.lists.push(&found)
    }

    /// Unqualified friend lookup is restricted to the innermost scope
    /// eligible to declare the friend.
    pub(crate) fn unqualified_friend_function_found(
        &mut self,
        f: DeclId,
        name: DeclName,
        local: bool,
    ) -> Option<ListId> {
        let raw = if local {
            let (raw, innermost) = self.local_friend_lookup(name);
            if !innermost {
                return Some(ListId::EMPTY);
            }
            raw
        } else {
            let scope = self.ast.decls.get(f).ctx()?;
            self.ast
                .lookup_local(scope, name)
                .iter_with_inline()
                .filter(|&(d, inline)| !inline && self.ast.decls.hidden_shadow(d).is_none())
                .filter_map(|(d, _)| self.module_visible_redecl(d))
                .collect()
        };
        Some(self.friend_function_found(&raw))
    }

    /// True if `list` carries any head requires-clause, parameter constraint,
    /// dependent non-type parameter type, or nested template-template head
    /// whose depth matters when comparing against a shallower candidate.
    fn head_needs_depth_shift(&self, list: TemplateParamListId) -> bool {
        let l = *self.ast.templates.param_list(list);
        if l.requires.is_some() {
            return true;
        }
        self.ast.lists.iter::<DeclId>(l.params).any(|p| {
            let info = self.ast.template_parm(p);
            info.is_some_and(|i| i.constraint.is_some())
                || (self.kind_of(p) == DeclKind::NonTypeTemplateParm
                    && self.ast.decls.get(p).ty().is_some_and(|t| self.ast.types.is_dependent(t)))
                || info.and_then(|i| i.params).is_some_and(|sub| self.head_needs_depth_shift(sub))
        })
    }

    /// Shifts a friend function template's `NewFn` from its lexical
    /// depth inside a templated class down to `target_depth` so
    /// [`Self::fn_corresponds`] compares signature, template head, and
    /// constraints at matching depth. Returns `None` if the friend depends on
    /// enclosing template parameters outside `target_depth`.
    pub(crate) fn friend_fn_new_at_depth(
        &mut self,
        f: DeclId,
        new: NewFn,
        target_depth: u16,
    ) -> Option<NewFn> {
        let Some(head) = new.head else { return Some(new) };
        let new_depth = self.ast.templates.param_list(head).depth;
        if new_depth <= target_depth {
            return Some(new);
        }
        if !self.ast.types.is_dependent(new.ty)
            && !self.head_needs_depth_shift(head)
            && new.requires.is_none()
        {
            return Some(new);
        }
        let mut levels = crate::templ::args::MultiLevelArgs::default();
        for _ in 0..target_depth {
            levels.push(kiln_ast::ids::ArgListId::EMPTY, f, crate::templ::args::LevelMode::Retain);
        }
        for _ in target_depth..new_depth {
            levels.push(
                kiln_ast::ids::ArgListId::EMPTY,
                f,
                crate::templ::args::LevelMode::Substitute,
            );
        }
        levels.push(kiln_ast::ids::ArgListId::EMPTY, f, crate::templ::args::LevelMode::Retain);
        let loc = self.ast.decls.get(f).loc();
        let kind = crate::templ::stack::FrameKind::ConstraintSubstitution;
        let refs_on = self.ast.written_refs.is_on();
        self.ast.written_refs.set_on(false);
        let pattern_nodes = self.ast.written_refs.set_pattern_nodes(false);
        let mut shifted = None;
        let _ = self.in_sfinae(kind, f, None, loc, |s| {
            let trapped = s.sfinae_errors();
            let mut sub = crate::templ::subst::Substituter::new(s, &levels);
            let Ok(sty) = sub.ty(new.ty, loc) else { return };
            let Ok(shead) = sub.friend_head(head, None) else { return };
            let strailing = match new.requires {
                Some(r) => match sub.constraint_expr(r) {
                    Ok(sr) => Some(sr),
                    Err(_) => return,
                },
                None => None,
            };
            drop(sub);
            if s.sfinae_errors() == trapped {
                shifted = Some(NewFn { ty: sty, head: Some(shead), requires: strailing, ..new });
            }
        });
        self.ast.written_refs.set_pattern_nodes(pattern_nodes);
        self.ast.written_refs.set_on(refs_on);
        shifted
    }

    /// The `FriendDecl` whose row describes the friend function or
    /// template pattern `f` declared with a qualified name in a templated
    /// class (`Sema::friend_fn_decls`), with its row's qualifier and where
    /// it begins, and whether its match waits for instantiation.
    pub(crate) fn qualified_friend_form(&self, f: DeclId) -> Option<(NnsId, Loc, bool)> {
        let fd = *self.friend_fn_decls.get(&f)?;
        let r = self.ast.decls.friend_form_row(fd)?;
        Some((r.qualifier?, r.qualifier_loc, r.flags.contains(FriendFormFlags::DEPENDENT)))
    }

    /// The context the last component of the non-dependent qualifier `n`
    /// names (a qualified friend's namespace or class).
    pub(crate) fn nns_last_context(&self, n: NnsId) -> Option<DeclId> {
        let t = &self.ast.types;
        match t.nns_view(n) {
            Nns::Global => Some(self.ast.tu),
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ns),
            Nns::Type { ty, .. } => {
                let r = t.as_record(ty).or_else(|| t.as_enum(ty))?;
                Some(self.ast.definition(r).unwrap_or(r))
            }
            _ => None,
        }
    }

    /// The elaborated type `ty` (`struct Y`) of a friend class written
    /// with qualifier `nns` beginning at `at`: the same type with that
    /// qualifier (spec/ast.md §23.2).
    pub fn friend_elaborated_type(&mut self, ty: QualType, nns: NnsId, at: Loc) -> QualType {
        if self.friend_class_template.is_some() {
            self.pending_friend_class_qual = Some((nns, at));
        }
        let t = &mut self.ast.types;
        if let kiln_ast::types::TypeView::Elaborated { keyword, named, .. } = t.view(ty.ty()) {
            let e = t.elaborated(keyword, Some(nns), named);
            t.qualify(e, ty.quals())
        } else {
            ty
        }
    }

    /// The declared function type of a friend kept with its type only.
    pub(crate) fn friend_fn_ty(&self, fd: DeclId) -> Option<QualType> {
        match self.ast.decls.friend_target(fd) {
            FriendTarget::Type { ty, .. } if self.ast.types.is_function(ty) => Some(ty),
            _ => None,
        }
    }
}
