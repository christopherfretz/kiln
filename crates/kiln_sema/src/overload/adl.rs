//! Argument-dependent lookup ([basic.lookup.argdep];
//! spec/sema-overload.md §2.2).

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupFlags;
use kiln_ast::names::DeclName;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;

use crate::Sema;
use crate::lookup::LookupKind;

/// The associated namespaces, classes and enumerations of a call's
/// arguments ([basic.lookup.argdep]/3): the finished-unit set
/// (`kiln_ast::assoc`, spec/ast.md §29.2).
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
        let (also, only) = self.adl_lookup_in(name, &assoc, out, explain, None);
        if out.len() > before {
            self.note_attempt_bound_lookup();
        }
        explain.then_some(AdlFacts { assoc, also, only, decls })
    }

    /// The search of argument-dependent lookup for `name` in the associated
    /// set `assoc` ([basic.lookup.argdep]/4): appends to `out` the
    /// `(decl, found)` pairs it does not already hold (by first
    /// declaration). With `explain`, returns the functions (first
    /// declarations) found that the first `out.len()` entries already held
    /// and those only this search found (else two empty lists); with `all`,
    /// appends there every function found, held or not, once each by first
    /// declaration (spec/ast.md §18.13.10).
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
                if flags.contains(LookupFlags::ADL_ONLY) {
                    if !self.friend_of_any(d, &assoc.classes) {
                        continue;
                    }
                } else if !self.module_adl_visible(raw, assoc) {
                    continue;
                }
                // As ordinary lookup (`Sema::found_now`).
                let d = if raw == d { d } else { self.newest_in_host_scope(d) };
                let f = self.ast.first(d);
                if let Some(all) = all.as_deref_mut()
                    && !all.iter().any(|&(o, _)| self.ast.first(o) == f)
                {
                    all.push((d, raw));
                }
                if let Some(i) = out.iter().position(|&(o, _)| self.ast.first(o) == f) {
                    let (o, hit) = out[i];
                    // The row's hit: ordinary lookup's stays, but for a
                    // default argument (`Sema::compare_hits`).
                    let hits = || r.iter_with_flags().map(|(x, _)| x);
                    let better = if i < ordinary {
                        self.fn_min_args(d) < self.fn_min_args(o)
                    } else {
                        !self.is_replaced_shadow(raw, hits())
                            && (self.is_replaced_shadow(hit, hits())
                                || self.compare_hits(raw, hit).is_gt())
                    };
                    if better {
                        out[i].1 = raw;
                    }
                    if self.scope_has_more_defaults(d, o) {
                        out[i].0 = d;
                    }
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
