//! Argument-dependent lookup ([basic.lookup.argdep];
//! spec/sema-overload.md §2.2).

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprDeps;
use kiln_ast::lookup::LookupFlags;
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    FOUND_INCOMPLETE_DEPTH, FOUND_INCOMPLETE_TEMPLATE_ID, FOUND_INCOMPLETE_UNSEARCHED,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;

use crate::Sema;
use crate::lookup::LookupKind;

/// The associated namespaces, classes and enumerations of a call's
/// arguments ([basic.lookup.argdep]/3): the finished-unit set
/// (`kiln_ast::assoc`, spec/ast.md §29.2).
use kiln_ast::assoc::AssocIncompleteReason;
pub(crate) use kiln_ast::assoc::AssocSet;

/// What an argument-dependent lookup saw, for lookup provenance
/// (spec/ast.md §18.7.4): returned by [`Sema::adl_lookup_explained`] when
/// asked for.
#[derive(Debug)]
pub(crate) struct AdlFacts {
    /// The associated set the lookup searched.
    pub assoc: AssocSet,
    /// The functions (first declarations) the lookup found that `out`
    /// already held: ordinary lookup found them too.
    pub also: Vec<DeclId>,
    /// The functions (first declarations) only this lookup found.
    pub only: Vec<DeclId>,
    /// The number of declarations when the lookup ran (its mark,
    /// spec/ast.md §18.17.1 case (b)).
    pub decls: usize,
    /// Every function the lookup found, once each, as `(decl, found)`
    /// (spec/ast.md §18.13.11).
    pub found: Vec<(DeclId, DeclId)>,
    /// Why `found` can miss a function ([`Sema::adl_unsearched`]).
    pub gaps: AdlGaps,
}

/// Why an argument-dependent lookup can miss a function
/// (spec/ast.md §18.13.11).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AdlGaps {
    /// `FOUND_INCOMPLETE_*` bits.
    pub flags: u8,
    /// The places behind `FOUND_INCOMPLETE_UNSEARCHED`; empty with the bit
    /// set when one of them is not known
    /// (`kiln_ast::written_refs::AdlSet::unsearched`).
    pub unsearched: Vec<DeclId>,
}

impl AdlGaps {
    /// Keep the mark even if one of the walks cannot give every place.
    fn from_places(
        mut flags: u8,
        mut unsearched: Vec<DeclId>,
        more: &AssocSet,
        elsewhere: &AssocSet,
    ) -> Self {
        if !unsearched.is_empty() {
            flags |= FOUND_INCOMPLETE_UNSEARCHED;
        }
        if more.is_incomplete() || elsewhere.is_incomplete() {
            unsearched.clear();
        }
        Self { flags, unsearched }
    }
}

/// Bound on re-instantiating associated classes
/// ([`Sema::adl_associated_set`]).
const MAX_DEPTH: u32 = kiln_ast::assoc::MAX_ASSOC_DEPTH;

pub(crate) use kiln_ast::assoc::is_class_kind;

impl Sema<'_, '_> {
    /// The associated entities of type `t` ([basic.lookup.argdep]/3):
    /// the concrete-type rule (`kiln_ast::assoc::add_type_associated_concrete`,
    /// matching clang's `[basic.lookup.argdep]/3.8` handling of function
    /// templates in overload-set arguments), with `std::meta` found by sema's
    /// qualified lookup (using-directives followed) and cached. Instantiating
    /// the associated class template specializations is
    /// [`Self::adl_associated_set`]'s part.
    pub(crate) fn assoc_type(&self, t: QualType, out: &mut AssocSet, depth: u32) {
        let meta = || self.std_meta_assoc();
        kiln_ast::assoc::add_type_associated_concrete(&self.ast, t, out, depth, &meta);
    }

    /// `std::meta` and `std::meta::operators` once `<meta>` declared them
    /// ([basic.lookup.argdep]/3.1, P2996R13).
    fn std_meta_assoc(&self) -> Option<kiln_ast::assoc::StdMeta> {
        let ns = if let Some(ns) = self.std_meta_ns.get() {
            ns
        } else {
            let std = self.intern("std");
            let found = self.lookup_qualified(self.ast.tu, std, LookupKind::Nested);
            let std =
                found.decls.iter().copied().find(|&d| self.kind_of(d) == DeclKind::Namespace)?;
            let meta = self.intern("meta");
            let found = self.lookup_qualified(std, meta, LookupKind::Nested);
            let ns =
                found.decls.iter().copied().find(|&d| self.kind_of(d) == DeclKind::Namespace)?;
            let ns = self.ast.primary_context(ns);
            self.std_meta_ns.set(Some(ns));
            ns
        };
        let operators = self.intern("operators");
        let found = self.lookup_qualified(ns, operators, LookupKind::Ordinary);
        let operators = found.decls.iter().copied().find(|&d| self.kind_of(d) == DeclKind::Enum);
        Some(kiln_ast::assoc::StdMeta { ns, operators })
    }

    /// The associated entities of argument `e`; an overload-set argument
    /// adds those of every function it names (/3, last bullet).
    pub(crate) fn assoc_arg(&self, e: ExprId, out: &mut AssocSet) {
        let mut x = self.ignore_parens(e);
        // The address of an overload set names it too (clang
        // `OverloadExpr::find`: `&f`, `(&f)`, `&(f)`).
        if self.ast.exprs.get(x).kind() == kiln_ast::expr::ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == kiln_ast::expr::UnaryOp::AddrOf
        {
            let sub = self.ignore_parens(self.ast.exprs.operand(x));
            if self.ast.exprs.get(sub).kind() == kiln_ast::expr::ExprKind::UnresolvedLookupExpr {
                x = sub;
            }
        }
        let n = self.ast.exprs.get(x);
        if n.kind() == kiln_ast::expr::ExprKind::UnresolvedLookupExpr {
            for d in self.ast.unresolved_decls(x) {
                // A function template contributes its pattern's type
                // (clang looks through to the templated declaration).
                let d = self.templated_or_self(self.ast.strip_shadow(d));
                if let Some(t) = self.ast.decls.get(d).ty() {
                    self.assoc_type(t, out, 0);
                }
            }
            return;
        }
        self.assoc_type(n.ty(), out, 0);
    }

    /// Why the lookup of `names` for `args` in the associated set `assoc`,
    /// which left the call with the candidates `held`, can miss a function
    /// that [basic.lookup.argdep] or another compiler finds, with the
    /// places it did not search (spec/ast.md §18.13.11). Completes no
    /// class.
    pub(crate) fn adl_unsearched(
        &self,
        names: &[DeclName],
        args: &[ExprId],
        assoc: &AssocSet,
        held: &[(DeclId, DeclId)],
    ) -> AdlGaps {
        let (more, unknown) = self.unsearched_by_template_id(args);
        let (mut flags, mut depth) = (0, assoc.incomplete_reasons());
        if unknown || !more.is_complete() || !assoc.contains_all(&more) {
            flags |= FOUND_INCOMPLETE_TEMPLATE_ID;
        }
        let more = self.named_by_arguments(args, assoc);
        depth |= more.incomplete_reasons();
        // Only this reason: a class template without a definition and an
        // invalid type have nothing to find, and neither has a
        // `std::meta::info` without `<meta>`.
        if depth.contains(AssocIncompleteReason::DepthLimit) {
            flags |= FOUND_INCOMPLETE_DEPTH;
        }
        let Some(elsewhere) = self.closures_declared_elsewhere(assoc, &more) else {
            return AdlGaps { flags: flags | FOUND_INCOMPLETE_UNSEARCHED, unsearched: Vec::new() };
        };
        let sets = [&more, &elsewhere];
        // Namespaces, each for its inline ones too, then classes. An
        // enumeration is no place: no lookup searches it, and the namespace
        // or class it is a member of is in the sets beside it.
        let classes = sets.iter().flat_map(|s| &s.classes);
        let classes = classes.filter(|d| !assoc.classes.contains(d)).copied();
        let friends = self.friends_declared_elsewhere(names, assoc, held, classes.clone());
        let namespaces = sets.iter().flat_map(|s| &s.namespaces).chain(&friends);
        let namespaces = namespaces.filter(|d| !assoc.namespaces.contains(d));
        let mut unsearched: Vec<DeclId> = Vec::new();
        for d in namespaces.map(|&d| self.ast.outermost_of_inline(d)).chain(classes) {
            if !unsearched.contains(&d) {
                unsearched.push(d);
            }
        }
        AdlGaps::from_places(flags, unsearched, &more, &elsewhere)
    }

    /// The associated entities of the explicit template arguments of the
    /// arguments that are template-ids naming functions, which the last
    /// sentence of [basic.lookup.argdep]/3 adds, g++ searches and clang does
    /// not; and whether they are not known, because one is dependent. A
    /// class that is not completed leaves the set incomplete.
    fn unsearched_by_template_id(&self, args: &[ExprId]) -> (AssocSet, bool) {
        let mut more = AssocSet::default();
        let mut unknown = false;
        for &a in args {
            let Some((targs, dependent)) = self.function_template_id(a) else { continue };
            // A dependent one makes the call dependent, so its lookup waits
            // for the instantiation: unknown if one gets here.
            unknown |= dependent;
            let meta = || self.std_meta_assoc();
            kiln_ast::assoc::add_args_associated_concrete(&self.ast, targs, &mut more, &meta);
        }
        (more, unknown)
    }

    /// What the types of `args` name beside `assoc`, their associated set
    /// ([basic.lookup.argdep]/3), as g++ takes it and clang does not: the
    /// class template specializations with dependent arguments in the type
    /// of a function template of an overload set, the class of a non-static
    /// member function a set names, with `&` or without it (a static one of
    /// the set may be meant), and the namespace of a closure type `assoc`
    /// left out as a template's (WP-6086).
    fn named_by_arguments(&self, args: &[ExprId], assoc: &AssocSet) -> AssocSet {
        let mut more = AssocSet::default();
        let meta = || self.std_meta_assoc();
        for &a in args {
            let x = self.addr_operand(a);
            if self.ast.exprs.get(x).ty() != QualType::OVERLOAD {
                if assoc.skipped_dependent() {
                    kiln_ast::assoc::add_type_named(&self.ast, self.ety(a), &mut more, &meta);
                }
                continue;
            }
            for d in self.overload_members(x) {
                let d = self.templated_or_self(self.ast.strip_shadow(d));
                if let Some(t) = self.ast.decls.get(d).ty() {
                    kiln_ast::assoc::add_type_named(&self.ast, t, &mut more, &meta);
                }
                if self.is_implicit_object_member(d)
                    && let Some(c) = self.ast.decls.get(d).ctx()
                {
                    kiln_ast::assoc::add_class_associated(&self.ast, c, &mut more, &meta);
                }
            }
        }
        more
    }

    /// The functions the overload set `x` (without parentheses and `&`)
    /// names.
    fn overload_members(&self, x: ExprId) -> Vec<DeclId> {
        if self.ast.exprs.get(x).kind() == kiln_ast::expr::ExprKind::UnresolvedLookupExpr {
            return self.ast.unresolved_decls(x);
        }
        self.member_overload(x)
            .and_then(|m| self.ovl.members.get(&m))
            .map_or_else(Vec::new, |m| m.decls.clone())
    }

    /// What closures in either walk bring where `assoc` does not hold
    /// the namespace their lambda-expression is written in: that namespace,
    /// and the class it is written in. It is the lambda of an alias
    /// template, which clang and kiln declare where the alias is used and
    /// g++ in the template's namespace.
    fn closures_declared_elsewhere(&self, assoc: &AssocSet, named: &AssocSet) -> Option<AssocSet> {
        let mut more = AssocSet::default();
        for &c in assoc.classes.iter().chain(&named.classes) {
            if self.ast.closure_lambda(c).is_none() {
                continue;
            }
            let ns = self.ast.closure_text_namespace(c)?;
            if !assoc.namespaces.contains(&ns) {
                more.namespaces.push(ns);
                kiln_ast::assoc::add_closure_text_class(&self.ast, c, &mut more);
            }
        }
        Some(more)
    }

    /// The namespaces outside `assoc` in which a searched or unsearched class befriends
    /// a function or function template with a name of `names` that is not
    /// in `held` (`friend void other::f(X);`). [basic.lookup.argdep]/4.2
    /// finds it, and so does g++ 16; clang and g++ 14 search the associated
    /// namespaces only. A specialization is not found by its name.
    fn friends_declared_elsewhere(
        &self,
        names: &[DeclName],
        assoc: &AssocSet,
        held: &[(DeclId, DeclId)],
        unsearched: impl Iterator<Item = DeclId>,
    ) -> Vec<DeclId> {
        let first = |d| self.ast.first(self.ast.strip_shadow(d));
        let is_held = |f| held.iter().any(|&(d, _)| first(d) == first(f));
        let mut places = Vec::new();
        for c in assoc.classes.iter().copied().chain(unsearched) {
            self.each_friend_of(c, |f| {
                if names.contains(&self.ast.decls.get(f).name())
                    && matches!(self.kind_of(f), DeclKind::Function | DeclKind::FunctionTemplate)
                    && self.ast.spec_info(f).is_none()
                {
                    let ns = self.ast.enclosing_namespace_by_ctx(f);
                    if !assoc.namespaces.contains(&ns) && !is_held(f) {
                        places.push(ns);
                    }
                }
            });
        }
        places
    }

    /// The explicit template arguments of argument `e` that is a
    /// template-id naming functions, or the address of one, and whether it
    /// is dependent. One function template's is resolved when it is named
    /// ([over.over]/5), before the call; several wait for the call.
    fn function_template_id(&self, e: ExprId) -> Option<(kiln_ast::ArgListId, bool)> {
        use kiln_ast::expr::{ExprKind, UnaryOp};
        let exprs = &self.ast.exprs;
        let mut x = self.ignore_parens(e);
        if exprs.get(x).kind() == ExprKind::UnaryOperator && exprs.unary_op(x) == UnaryOp::AddrOf {
            x = self.ignore_parens(exprs.operand(x));
        }
        let n = exprs.get(x);
        let targs = match n.kind() {
            ExprKind::UnresolvedLookupExpr => self.ast.templates.expr_targs.get(x).copied(),
            // Not a variable template's.
            ExprKind::DeclRefExpr | ExprKind::MemberExpr
                if n.ty() == QualType::OVERLOAD || self.ast.types.is_function(n.ty()) =>
            {
                match self.ast.member_access_name(x) {
                    Some(m) => m.template_args,
                    None => exprs.decl_ref_extra(x).and_then(|r| r.template_args),
                }
            }
            _ => None,
        };
        Some((targs?, n.deps().intersects(ExprDeps::TYPE | ExprDeps::VALUE)))
    }

    /// Argument-dependent lookup of `name` (an identifier or an
    /// `operator@`, [over.match.oper]/3.2) for a call with `args`
    /// ([basic.lookup.argdep]/4): the functions and function templates
    /// declared in the associated namespaces (using-directives ignored),
    /// including hidden friends of the associated classes, that `out`
    /// does not already hold (compared by first declaration). Appends
    /// `(decl, found)` pairs to `out`.
    ///
    /// Each associated class that is an undefined class template
    /// specialization is instantiated first, from `loc` (clang
    /// `addAssociatedClassesAndNamespaces` calls `isCompleteType`): its
    /// hidden friends ([temp.inst]/3) and bases are then associated.
    pub(crate) fn adl_lookup_dn(
        &mut self,
        name: DeclName,
        args: &[ExprId],
        loc: Loc,
        out: &mut Vec<(DeclId, DeclId)>,
    ) {
        self.adl_lookup_explained(name, args, loc, out, false);
    }

    /// The associated namespaces, classes and enumerations of `args`
    /// ([basic.lookup.argdep]/3), instantiating any incomplete associated
    /// class template specializations from `loc` so their bases and hidden
    /// friends are included, tracking per-namespace bringer entities
    /// (spec/ast.md §18.7.4, WP-3885). Called only when written-reference
    /// recording is on.
    pub(crate) fn adl_associated_set_with_bringers(
        &mut self,
        args: &[ExprId],
        loc: Loc,
    ) -> AssocSet {
        self.adl_associated_set_with(args, loc, true)
    }

    pub(crate) fn adl_associated_set_with(
        &mut self,
        args: &[ExprId],
        loc: Loc,
        with_bringers: bool,
    ) -> AssocSet {
        let make = || if with_bringers { AssocSet::with_bringers() } else { AssocSet::default() };
        let mut assoc = make();
        for &a in args {
            self.assoc_arg(a, &mut assoc);
        }
        // Instantiating a class can associate more (its bases); bounded.
        for _ in 0..MAX_DEPTH {
            let pending: Vec<DeclId> = assoc
                .classes
                .iter()
                .copied()
                .filter(|&c| {
                    (self.ast.spec_info(c).is_some() || self.ast.instantiated_from(c).is_some())
                        && self.ast.definition(c).is_none()
                        && !self.ast.decls.get(c).has(kiln_ast::decl::DeclFlags::INVALID)
                })
                .collect();
            if pending.is_empty() || self.inst.fatal {
                break;
            }
            let mut grew = false;
            for c in pending {
                grew |= self.instantiate_class(c, loc, false) && self.ast.definition(c).is_some();
            }
            if !grew {
                break;
            }
            assoc = make();
            for &a in args {
                self.assoc_arg(a, &mut assoc);
            }
        }
        // G3 (spec/ast.md §18.14.11, WP-5055): the friend lists of the
        // associated classes are read.
        for &c in &assoc.classes {
            self.note_class_read(c);
        }
        // In an evaluation session's run: every associated class this
        // lookup would have instantiated reaches its kept instantiation
        // (spec/eval-session.md §5.1 `Class`).
        if self.eval_replay.is_some() {
            for i in 0..assoc.classes.len() {
                let c = assoc.classes[i];
                self.sess_reach_class_decl(c, loc);
            }
        }
        assoc
    }

    /// [`Sema::adl_lookup_dn`], returning what it saw when `explain`
    /// (spec/ast.md §18.7.4; `None` otherwise).
    pub(crate) fn adl_lookup_explained(
        &mut self,
        name: DeclName,
        args: &[ExprId],
        loc: Loc,
        out: &mut Vec<(DeclId, DeclId)>,
        explain: bool,
    ) -> Option<AdlFacts> {
        let assoc = self.adl_associated_set_with(args, loc, explain);
        // Rule B (spec/ast.md §18.14.11): the associated classes and
        // namespaces, and so the hidden friends found, come from the
        // base-specifier choice of each class whose bases were entered.
        self.note_adl_bases_read(assoc.bases_expanded());
        let decls = self.ast.decls.len();
        let before = out.len();
        let mut found = Vec::new();
        let all = explain.then_some(&mut found);
        let (also, only) = self.adl_lookup_in(name, &assoc, out, explain, all);
        if out.len() > before {
            self.note_attempt_bound_lookup();
        }
        explain.then(|| {
            let gaps = self.adl_unsearched(&[name], args, &assoc, out);
            AdlFacts { assoc, also, only, decls, found, gaps }
        })
    }

    /// The search of argument-dependent lookup for `name` in the associated
    /// set `assoc` ([basic.lookup.argdep]/4): appends to `out` the
    /// `(decl, found)` pairs it does not already hold (by first
    /// declaration). With `explain`, returns the functions (first
    /// declarations) found that the first `out.len()` entries already held
    /// and those only this search found (else two empty lists); with `all`,
    /// appends there every function found, held or not, once each by first
    /// declaration (spec/ast.md §18.13.10, §18.13.11).
    pub(crate) fn adl_lookup_in(
        &mut self,
        name: DeclName,
        assoc: &AssocSet,
        out: &mut Vec<(DeclId, DeclId)>,
        explain: bool,
        mut all: Option<&mut Vec<(DeclId, DeclId)>>,
    ) -> (Vec<DeclId>, Vec<DeclId>) {
        let mut also = Vec::new();
        // The candidates ordinary lookup found, before this lookup's.
        let ordinary = out.len();
        for &ns in &assoc.namespaces {
            let r = self.ast.lookup_local(ns, name);
            for (raw, flags) in r.iter_with_flags() {
                let d = self.ast.strip_shadow(raw);
                let k = self.kind_of(d);
                if !(k == DeclKind::Function || k == DeclKind::FunctionTemplate) {
                    continue;
                }
                let raw = if flags.contains(LookupFlags::ADL_ONLY) {
                    if !self.friend_of_any(d, &assoc.classes) {
                        continue;
                    }
                    raw
                } else if let Some(visible) = self.module_adl_redecl(raw, assoc) {
                    visible
                } else {
                    continue;
                };
                let d = self.ast.strip_shadow(raw);
                // As ordinary lookup (`Sema::found_now`).
                let d = if raw == d { d } else { self.newest_in_host_scope(d) };
                let f = self.ast.first(d);
                if let Some(all) = all.as_deref_mut()
                    && !all.iter().any(|&(o, _)| self.ast.first(o) == f)
                {
                    all.push((d, raw));
                }
                if out.iter().any(|&(o, _)| self.ast.first(o) == f) {
                    if explain
                        && !also.contains(&f)
                        && out[..ordinary].iter().any(|&(o, _)| self.ast.first(o) == f)
                    {
                        also.push(f);
                    }
                    continue;
                }
                out.push((d, raw));
            }
        }
        self.note_adl_candidates(&out[ordinary..]);
        let only = if explain {
            out[ordinary..].iter().map(|&(d, _)| self.ast.first(d)).collect()
        } else {
            Vec::new()
        };
        (also, only)
    }

    /// All classes in `classes` (in `classes` order) that declare `d` (or
    /// its template pattern) as a friend (spec/ast.md §18.16, WP-3885).
    pub(crate) fn friend_classes_in(&self, d: DeclId, classes: &[DeclId]) -> Vec<DeclId> {
        let mut hit = Vec::new();
        let mut note = |x: DeclId| {
            if let Some(l) = self.ast.decls.lexical_ctx(x) {
                let c = self.ast.first(l);
                if classes.contains(&c) && !hit.contains(&c) {
                    hit.push(c);
                }
            }
        };
        note(d);
        let mut cur = Some(self.ast.latest(self.pattern_of(d).unwrap_or(d)));
        while let Some(x) = cur {
            note(x);
            cur = self.ast.prev(x);
        }
        classes.iter().copied().filter(|c| hit.contains(c)).collect()
    }

    /// True if some declaration of `d` is lexically in one of `classes`
    /// (a friend declaration, [basic.lookup.argdep]/4.2). A template's
    /// declarations are its pattern's: the template decl that holds the
    /// lookup entry is only the latest one's.
    fn friend_of_any(&self, d: DeclId, classes: &[DeclId]) -> bool {
        let in_assoc = |x: DeclId| {
            self.ast.decls.lexical_ctx(x).is_some_and(|l| classes.contains(&self.ast.first(l)))
        };
        if in_assoc(d) {
            return true;
        }
        let mut cur = Some(self.ast.latest(self.pattern_of(d).unwrap_or(d)));
        while let Some(x) = cur {
            if in_assoc(x) {
                return true;
            }
            cur = self.ast.prev(x);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiln_ast::Ast;
    use kiln_ast::types::{TargetTypes, TypeContext};
    use kiln_source::symbol::Interner;
    use std::sync::Arc;

    #[test]
    fn incomplete_closure_walk_leaves_only_the_mark() {
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(TargetTypes::default()));
        let named = AssocSet::default();
        let elsewhere = kiln_ast::assoc::associated_entities(&ast, QualType::ERROR);
        assert!(elsewhere.is_incomplete());
        let gaps = AdlGaps::from_places(0, vec![ast.tu], &named, &elsewhere);
        assert_eq!(gaps.flags, FOUND_INCOMPLETE_UNSEARCHED);
        assert!(gaps.unsearched.is_empty());
    }

    /// Put a closure declared in the translation unit under a text owner
    /// in a class template. The named walk is complete (no overloads)
    /// but the text walk cannot supply the template's class (WP-6876).
    #[test]
    fn a_missing_text_class_withholds_even_the_known_namespace() {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::TagKind;
        use kiln_ast::lambda::LambdaData;
        use kiln_source::Loc;

        crate::written_keys::tests::with_sema(|s| {
            let ast = &mut s.ast;
            let loc = Loc::from_raw(10);
            let head = |ctx| DeclHead::new(ctx, DeclName::EMPTY, loc);
            let tu = ast.tu;
            let ns = ast.builder().namespace(head(tu), false, None);
            let owner = ast.builder().record(head(ns), TagKind::Struct, None);
            let params = ast.builder().template_param_list(loc, loc, loc, 0, &[], None);
            ast.builder().template_decl(DeclKind::ClassTemplate, owner, params, None);
            let c = ast.builder().closure_record(head(tu), false);
            let lambda = ast.exprs.lambdas.push(LambdaData::new(c, loc));
            ast.decls.set_closure(c, lambda);
            ast.set_closure_owner(c, owner);
            let mut assoc = AssocSet::default();
            assoc.classes.push(c);
            assoc.namespaces.push(tu);
            assert_eq!(s.ast.closure_text_namespace(c), Some(ns));
            let gaps = s.adl_unsearched(&[], &[], &assoc, &[]);
            assert_eq!(gaps.flags, FOUND_INCOMPLETE_UNSEARCHED);
            assert!(gaps.unsearched.is_empty());

            // A broken chain cannot certify even the text namespace.
            s.ast.set_closure_owner(c, c);
            assert_eq!(s.ast.closure_text_namespace(c), None);
            assert_eq!(s.adl_unsearched(&[], &[], &assoc, &[]), gaps);
        });
    }
}
