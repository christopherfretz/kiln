//! Access control ([class.access]; spec/sema-class.md §2.4; WP-066b): a
//! port of clang's `SemaAccess.cpp` without dependent contexts.
//!
//! A check names the entity (a member, or a base class for a
//! derived-to-base conversion), the naming class ([class.access.base]/5)
//! and, for a non-static member named through an object expression, the
//! object's class ([class.protected]).

use kiln_ast::decl::{Access, DeclKind, FriendKind};
use kiln_ast::written_refs::{DefOnlySite, DependentBaseAnswer};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, TokenPlace};

use super::{AccessCheck, HeldPart};
use crate::Sema;
use crate::conv::bases::{
    BasePath, MAX_DEPTH, all_bases, base_paths, class_bases, is_derived_from, path_at, same_class,
};
use crate::lookup::LookupKind;

/// Restrictiveness: public < protected < private < none (clang's
/// `AccessSpecifier` order).
const fn rank(a: Access) -> u8 {
    match a {
        Access::Public => 0,
        Access::Protected => 1,
        Access::Private => 2,
        Access::None => 3,
    }
}

fn max_access(a: Access, b: Access) -> Access {
    if rank(a) >= rank(b) { a } else { b }
}

/// clang `CXXRecordDecl::MergeAccess`: the access of a declaration with
/// access `decl` reached along a path with access `path`.
fn merge_access(path: Access, decl: Access) -> Access {
    if decl == Access::Private { Access::None } else { max_access(path, decl) }
}

/// The classes and functions whose members and friends the current
/// context is (clang `EffectiveContext`), first declarations.
#[derive(kiln_snap::Snap)]
struct EffectiveContext {
    records: Vec<DeclId>,
    functions: Vec<DeclId>,
    /// The [temp.friend]/5 `FriendDecl`s naming one of them, and whether
    /// only speculatively (a member of a pattern;
    /// [`Sema::member_friend_grants`]).
    member_friends: Vec<(DeclId, bool)>,
}

/// What is being accessed (clang `AccessTarget`).
#[derive(Clone, Copy)]
struct Target {
    /// The member (`None` for a base class access).
    member: Option<DeclId>,
    /// The member's access in its declaring class.
    decl_access: Access,
    /// The class declaring the member, or the base class.
    declaring: DeclId,
    /// A non-static data member or member function.
    instance_member: bool,
    /// The class of the object expression for an instance member (the
    /// instance context), unless suppressed.
    object: Option<DeclId>,
}

/// One state of the [`Sema::find_best_path`] fold (clang `FindBestPath`)
/// after the base-specifiers from some class down to the declaring class:
/// the access so far, whether the instance context was dropped (a step
/// granted access, so [class.protected] no longer applies), and whether a
/// step above a private one ended the path (its access is then none).
#[derive(Clone, Copy, PartialEq, Eq)]
struct PathState {
    acc: Access,
    cleared: bool,
    done: bool,
}

impl PathState {
    fn final_access(self) -> Access {
        if self.done { Access::None } else { self.acc }
    }
}

/// The [`PathState`]s some path from a class reaches, each with the first
/// such path, as base-clause positions from that class.
type PathStates = Vec<(PathState, Vec<usize>)>;

/// The held selections of one list of [`Sema::dependent_access`] in the
/// order of their tokens. A class with many constrained members asks once
/// for each member, also while its list still grows.
#[derive(Debug, Default)]
pub(crate) struct HeldIndex {
    /// The rows of the list before this one are entered.
    seen: usize,
    /// The place of a held row and its number, by place.
    rows: Vec<(TokenPlace, usize)>,
}

impl HeldIndex {
    /// Enters row `i`: mostly the last, as rows are recorded while the
    /// tokens are parsed.
    fn insert(&mut self, place: TokenPlace, i: usize) {
        let last = self.rows.last().is_none_or(|r| r.0 <= place);
        let at = if last { self.rows.len() } else { self.rows.partition_point(|r| r.0 <= place) };
        self.rows.insert(at, (place, i));
    }

    /// The rows at the tokens `lo..=hi`, in the order they were recorded.
    fn between(&self, lo: &TokenPlace, hi: &TokenPlace) -> Vec<usize> {
        let from = self.rows.partition_point(|r| r.0 < *lo);
        let rows = self.rows[from..].iter().take_while(|r| r.0 <= *hi);
        let mut found: Vec<usize> = rows.map(|r| r.1).collect();
        found.sort_unstable();
        found
    }
}

impl Sema<'_, '_> {
    /// The class that declares member `d` (enumerators of an unscoped
    /// enumeration declared in a class belong to the class).
    pub(crate) fn declaring_class(&self, d: DeclId) -> Option<DeclId> {
        let mut cur = self.ast.decls.get(d).ctx();
        for _ in 0..64 {
            let c = cur?;
            match self.kind_of(c) {
                DeclKind::CXXRecord => return Some(c),
                DeclKind::Enum => cur = self.ast.decls.get(c).ctx(),
                _ => return None,
            }
        }
        None
    }

    fn effective_context(&mut self) -> EffectiveContext {
        self.effective_context_at(self.access_start())
    }

    /// The context access is checked from: the use's while a
    /// namespace-scope alias template is substituted
    /// ([`Sema::access_ctx`]), else the current one (the class of a
    /// static data member being initialized out of line).
    pub(crate) fn access_start(&self) -> DeclId {
        if let Some(c) = self.access_ctx {
            return c;
        }
        self.initializing.and_then(|v| self.ast.decls.get(v).ctx()).unwrap_or(self.ctx)
    }

    /// The effective context of a declaration in context `start`.
    fn effective_context_at(&mut self, start: DeclId) -> EffectiveContext {
        let mut ec = EffectiveContext {
            records: Vec::new(),
            functions: Vec::new(),
            member_friends: Vec::new(),
        };
        let mut cur = Some(start);
        for _ in 0..10_000 {
            let Some(c) = cur else { break };
            let n = self.ast.decls.get(c);
            match n.kind() {
                DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization => {
                    ec.records.push(self.ast.first(c));
                    cur = n.ctx();
                }
                k if k.is_function() => {
                    ec.functions.push(self.ast.first(c));
                    cur = match self.friend_decl_of(c) {
                        Some(f) => self.ast.decls.lexical_ctx(f).or(n.ctx()),
                        None => n.ctx(),
                    };
                }
                DeclKind::TranslationUnit | DeclKind::Namespace => break,
                _ => cur = n.ctx(),
            }
        }
        if !self.member_friends.by_friend.is_empty() {
            let members: Vec<DeclId> = ec.records.iter().chain(&ec.functions).copied().collect();
            ec.member_friends = self.member_friend_grants(&members);
        }
        ec
    }

    /// The friend declaration function `f` takes its lexical context
    /// from: `f` itself, or for a specialization of a friend function
    /// template, that template (or its pattern). A friend defined in a
    /// class is in the scope of that class ([class.friend]/7), so its
    /// effective context continues there, into the enclosing classes
    /// (clang's `EffectiveContext` walks `getLexicalDeclContext`).
    pub(crate) fn friend_decl_of(&self, f: DeclId) -> Option<DeclId> {
        let is_friend = |d: DeclId| self.ast.decls.get(d).misc().friend() != FriendKind::None;
        // A specialization is marked friend too, but declared at
        // namespace scope: the template's own declaration is the one in
        // the class.
        if let Some((_, s)) = self.ast.spec_info(f) {
            let t = s.template;
            let from = std::iter::once(t).chain(self.pattern_of(t)).find(|&d| is_friend(d));
            if from.is_some() {
                return from;
            }
        }
        is_friend(f).then_some(f)
    }

    /// True if `a` is `b` or derived from it.
    pub(crate) fn derived_inclusive(&self, a: DeclId, b: DeclId) -> bool {
        same_class(self, a, b) || is_derived_from(self, a, b)
    }

    /// The first declarations befriended by class `r`.
    pub(crate) fn friends_of(&self, r: DeclId) -> Vec<DeclId> {
        let def = self.ast.definition(r).unwrap_or(r);
        // A class still being defined, here or outside the instantiation
        // context in progress (`VTraits<V>` instantiated inside `V`, which
        // befriends it): its friends are not on the record yet.
        let mut open =
            self.classes.iter().rev().chain(self.suspended_classes.iter().rev().flatten());
        if let Some(b) = open.find(|b| same_class(self, b.record, def)) {
            return b.friends.clone();
        }
        self.ast
            .decls
            .cold
            .friends
            .get(def)
            .map(|&l| self.ast.lists.iter::<DeclId>(l).collect())
            .unwrap_or_default()
    }

    /// clang `GetFriendKind`: whether the context is a friend of `class`.
    fn is_friend(&self, ec: &EffectiveContext, class: DeclId) -> bool {
        self.friends_of(class).into_iter().any(|f| {
            let f = self.ast.first(f);
            match self.kind_of(f) {
                // [temp.friend]/1: every specialization of a befriended
                // template is a friend (and the pattern, for uses inside
                // its definition).
                DeclKind::FunctionTemplate => {
                    ec.functions.iter().any(|&g| self.friend_template_of(g) == Some(f))
                }
                DeclKind::ClassTemplate => {
                    ec.records.iter().any(|&r| self.friend_template_of(r) == Some(f))
                }
                // `template<class T> friend class A<T>::Member;`
                // ([temp.friend]/5): matched when the context was formed.
                DeclKind::Friend => match ec.member_friends.iter().find(|m| m.0 == f) {
                    Some(&(_, speculative)) => {
                        if speculative {
                            self.speculative_friend.set(true);
                        }
                        true
                    }
                    None => false,
                },
                // A befriended specialization of the function template
                // whose definition is being parsed may be the context once
                // instantiated: decided then (clang's `MightInstantiateTo`
                // making the check dependent).
                k if k.is_function() => {
                    if ec.functions.contains(&f) {
                        return true;
                    }
                    if self.ast.spec_info(f).is_some_and(|(_, s)| {
                        let t = Some(self.ast.first(self.inst_template(s.template)));
                        ec.functions.iter().any(|&g| {
                            self.ast.described_template(self.ast.first(g)).is_some()
                                && self.friend_template_of(g) == t
                        })
                    }) {
                        self.speculative_friend.set(true);
                        return true;
                    }
                    // A befriended member of a class template
                    // specialization (`friend void Q<int>::f(int);`) when
                    // the context is the member's pattern: decided in each
                    // instantiation of the pattern, where only the
                    // befriended one passes (clang's `MightInstantiateTo`).
                    // So is a function of another entity that looks like
                    // the befriended one.
                    let spec = self.ast.instantiated_from(f).is_some_and(|p| {
                        let p = self.ast.first(p);
                        ec.functions.contains(&p)
                    }) || ec.functions.iter().any(|&g| self.might_be_function(g, f));
                    if spec {
                        self.speculative_friend.set(true);
                    }
                    spec
                }
                // Likewise a befriended class template specialization
                // (`friend struct X<int>;`, or `X<T>` once its class is
                // instantiated, [temp.friend]) when the context is the
                // pattern or a partial specialization of that template.
                _ => {
                    if ec.records.iter().any(|&r| same_class(self, r, f)) {
                        return true;
                    }
                    let spec = self.ast.spec_info(f).is_some_and(|(_, s)| {
                        let t = Some(self.ast.first(s.template));
                        ec.records.iter().any(|&r| {
                            (self.ast.described_template(self.ast.first(r)).is_some()
                                || self.ast.partial_spec_info(r).is_some())
                                && self.friend_template_of(r) == t
                        })
                    });
                    if spec {
                        self.speculative_friend.set(true);
                    }
                    spec
                }
            }
        })
    }

    /// The (first declaration of the) template `d` is a specialization,
    /// partial specialization or pattern of.
    pub(crate) fn friend_template_of(&self, d: DeclId) -> Option<DeclId> {
        let t = match self.ast.spec_info(d) {
            Some((_, s)) => Some(s.template),
            None => self
                .ast
                .partial_spec_info(d)
                .map(|(_, p)| p.template)
                .or_else(|| self.ast.described_template(self.ast.first(d))),
        };
        t.map(|t| self.ast.first(t))
    }

    /// clang `GetProtectedFriendKind`: friendship of any class `P` with
    /// `instance` derived from `P` derived from `naming`.
    /// The classes on the paths from `instance` to `naming` are its bases
    /// derived from `naming` (and `naming`), each tried once rather than
    /// once per path (WP-3404).
    fn is_protected_friend(&self, ec: &EffectiveContext, instance: DeclId, naming: DeclId) -> bool {
        let mut cands = vec![instance];
        if !same_class(self, instance, naming) {
            cands.extend(all_bases(self, instance));
        }
        cands
            .into_iter()
            .filter(|&p| self.derived_inclusive(p, naming))
            .any(|p| self.is_friend(ec, p))
    }

    /// clang `HasAccess`: whether an entity with access `access` as a
    /// member of `naming` is accessible in `ec`.
    fn has_access(
        &self,
        ec: &EffectiveContext,
        naming: DeclId,
        access: Access,
        t: &Target,
    ) -> bool {
        match access {
            Access::Public => return true,
            Access::None => return false,
            Access::Private | Access::Protected => {}
        }
        // A context class not known to derive from `naming` that has a
        // dependent base may still turn out to (clang's `AR_dependent`
        // from `IsDerivedFromInclusive`): decided in each instantiation.
        let mut dependent = false;
        for &r in &ec.records {
            if access == Access::Private {
                if same_class(self, r, naming) {
                    return true;
                }
                dependent |= self.might_instantiate_to(r, naming);
                continue;
            }
            if !self.derived_inclusive(r, naming) {
                dependent |=
                    self.has_dependent_bases_in(r, 0) || self.might_instantiate_to(r, naming);
                continue;
            }
            match t.object {
                None => {
                    if !t.instance_member || same_class(self, naming, r) {
                        return true;
                    }
                }
                Some(ic) => {
                    if self.derived_inclusive(ic, r) {
                        return true;
                    }
                }
            }
        }
        let friend = if access == Access::Protected && t.instance_member {
            match t.object {
                None => self.is_friend(ec, naming),
                Some(ic) => self.is_protected_friend(ec, ic, naming),
            }
        } else {
            self.is_friend(ec, naming)
        };
        if !friend && dependent {
            // [class.protected], [temp.dep.type]: re-checked against the
            // instantiated class ([`Sema::replay_dependent_access`]).
            self.speculative_friend.set(true);
            return true;
        }
        friend
    }

    /// Whether the templated function `g`, whose definition is being
    /// checked, might instantiate to the befriended function `f` (clang's
    /// `MightInstantiateTo` for two functions): the same name, the same
    /// namespace or class (any class if `g`'s is dependent), as many
    /// parameters, and a return type and parameter types that are equal
    /// or dependent. Conservative: `template<class U> int F::f(U);` never
    /// instantiates to the non-template `int F::f(int);`, but its access
    /// is decided in its instantiations all the same. Function
    /// qualifiers are not compared.
    fn might_be_function(&self, g: DeclId, f: DeclId) -> bool {
        let dependent = |d: DeclId| {
            self.ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
                || self.ast.described_template(d).is_some()
                || self.ast.partial_spec_info(d).is_some()
        };
        let (ng, nf) = (self.ast.decls.get(g), self.ast.decls.get(f));
        if ng.name() != nf.name() || !dependent(g) {
            return false;
        }
        let (cg, cf) = (ng.ctx().map(|c| self.ast.first(c)), nf.ctx().map(|c| self.ast.first(c)));
        let class = |c: DeclId| self.ast.decls.record(c).is_some();
        if cg != cf && !(cg.is_some_and(|c| class(c) && dependent(c)) && cf.is_some_and(class)) {
            return false;
        }
        let t = &self.ast.types;
        let (Some(pg), Some(pf)) =
            (ng.ty().and_then(|x| t.proto(x)), nf.ty().and_then(|x| t.proto(x)))
        else {
            return false;
        };
        let might =
            |a: QualType, b: QualType| t.same_type(a, b) || t.is_dependent(a) || t.is_dependent(b);
        let (xg, xf) = (t.params(pg), t.params(pf));
        might(pg.ret(), pf.ret())
            && xg.len() == xf.len()
            && xg.iter().zip(xf).all(|(a, b)| might(*a, *b))
    }

    /// Whether the templated class `r` (a class template's pattern or a
    /// partial specialization) may instantiate to the specialization
    /// `naming` of the same template (clang's `MightInstantiateTo`):
    /// `A<int>`'s private members named in `A<T>` are accessible in the
    /// instantiation `A<int>`, so the check waits for it.
    fn might_instantiate_to(&self, r: DeclId, naming: DeclId) -> bool {
        self.ast.spec_info(naming).is_some()
            && (self.ast.described_template(self.ast.first(r)).is_some()
                || self.ast.partial_spec_info(r).is_some())
            && self
                .friend_template_of(r)
                .is_some_and(|t| self.friend_template_of(naming) == Some(t))
    }

    /// Whether class `c` or a (non-dependent) base of it, transitively,
    /// has a dependent base ([temp.dep.type]; clang's
    /// `IsDerivedFromInclusive` answering `AR_dependent` and
    /// `CXXRecordDecl::hasAnyDependentBases`).
    pub(crate) fn has_dependent_bases_in(&self, c: DeclId, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        let Some(def) = self.ast.definition(c) else { return false };
        if !self.ast.decls.get(def).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            self.is_dependent_type(b.ty)
                || self
                    .ast
                    .types
                    .as_record(b.ty)
                    .is_some_and(|r| self.has_dependent_bases_in(r, depth + 1))
        })
    }

    /// Why an object of class `c` makes an unrooted member-access qualifier
    /// after `.`/`->` dependent for route recording (WP-5523, WP-5764).
    ///
    /// A concrete class (not declared in a dependent context) is never
    /// dependent. A templated class `c` is dependent unless all three hold:
    /// (i) `c` has a definition (or is being defined);
    /// (ii) `c` is the current instantiation by context (the class whose member
    ///      is being parsed or a class enclosing it), not a sibling, nested, or
    ///      forward-declared member class;
    /// (iii) no base of `c` (directly or transitively) has a dependent type
    ///       (no look-through of member-class bases of the current
    ///       instantiation; any missing definition or depth cap fails closed).
    ///
    /// The first condition that fails names the site form.
    pub(crate) fn member_class_def_only_site(&self, c: DeclId) -> Option<DefOnlySite> {
        let first = self.ast.first(c);
        let def_opt = self.ast.definition(c);
        let templated = self.ast.decls.get(first).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            || def_opt.is_some_and(|d| {
                self.ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            });
        if !templated {
            return None;
        }
        let Some(def) = def_opt else { return Some(DefOnlySite::TemplatedClass) };
        if !self.encloses(c, self.ctx) && !self.in_declarator_scope_of(c) {
            return Some(DefOnlySite::TemplatedClass);
        }
        self.has_dependent_bases_fail_closed(def, 0).then_some(DefOnlySite::DependentBase)
    }

    fn has_dependent_bases_fail_closed(&self, c: DeclId, depth: u32) -> bool {
        if depth > 64 {
            return true;
        }
        let Some(def) = self.ast.definition(c) else { return true };
        if !self.ast.decls.get(def).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            self.is_dependent_type(b.ty)
                || self
                    .ast
                    .types
                    .as_record(b.ty)
                    .is_some_and(|r| self.has_dependent_bases_fail_closed(r, depth + 1))
        })
    }

    /// Whether class `c` has a dependent base, itself or through a base, as
    /// far as the text up to here says (spec/ast.md §18.16.9, WP-5764).
    /// Unlike [`Self::has_dependent_bases_fail_closed`] it keeps "not known"
    /// apart: no definition yet, a class still being defined (its bases are
    /// recorded at the end of the base clause), an invalid class (a base can
    /// have been dropped), or the depth cap. A dependent base anywhere is
    /// `Yes` all the same.
    pub(crate) fn dependent_base_answer(&self, c: DeclId, depth: u32) -> DependentBaseAnswer {
        let Some(def) = self.ast.definition(c).filter(|_| depth <= 64) else {
            return DependentBaseAnswer::Unknown;
        };
        let decl = self.ast.decls.get(def);
        if !decl.has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
            return DependentBaseAnswer::No;
        }
        let open = self
            .ast
            .decls
            .record(def)
            .is_none_or(|r| r.defn.contains(kiln_ast::decl::DefinitionBits::BEING_DEFINED));
        let mut answer = if open || decl.has(kiln_ast::decl::DeclFlags::INVALID) {
            DependentBaseAnswer::Unknown
        } else {
            DependentBaseAnswer::No
        };
        for b in self.ast.decls.bases(def, &self.ast.lists) {
            let base = match self.ast.types.as_record(b.ty) {
                _ if self.is_dependent_type(b.ty) => DependentBaseAnswer::Yes,
                Some(r) => self.dependent_base_answer(r, depth + 1),
                None => DependentBaseAnswer::Unknown,
            };
            match base {
                DependentBaseAnswer::Yes => return base,
                DependentBaseAnswer::Unknown => answer = base,
                DependentBaseAnswer::No => {}
            }
        }
        answer
    }

    /// The class containing the `j`th base-specifier of `p`, a path from
    /// `naming`.
    fn deriving_class(naming: DeclId, p: &BasePath, j: usize) -> DeclId {
        if j == 0 { naming } else { p.classes[j - 1] }
    }

    fn spec_access(&self, deriving: DeclId, spec: u32) -> Access {
        self.base_access(deriving, self.ast.decls.base_spec(spec).access)
    }

    /// clang `FindBestPath`: the most permissive path from `naming` to the
    /// target's declaring class, with its access; of several, the first in
    /// base-specifier order. The access of a path is a fold over its
    /// base-specifiers from the declaring class up ([`PathState`]), so the
    /// search keeps, per class, each state some path from it reaches, with
    /// the first such path: every class is folded once, however many
    /// paths reach it (a virtual lattice has 2^N; WP-3404), and no path is
    /// lost to a cap ([class.paths]/1: the path that gives most access).
    fn find_best_path(
        &self,
        ec: &EffectiveContext,
        t: &Target,
        naming: DeclId,
        final_access: Access,
    ) -> Option<(Access, BasePath)> {
        if same_class(self, naming, t.declaring) {
            return None;
        }
        let init = PathState { acc: final_access, cleared: false, done: false };
        let mut memo = FxHashMap::default();
        let states = self.path_states(ec, t, naming, init, 0, &mut memo, &mut false);
        let (st, positions) = states.into_iter().min_by(|(a, p), (b, q)| {
            rank(a.final_access()).cmp(&rank(b.final_access())).then_with(|| p.cmp(q))
        })?;
        Some((st.final_access(), path_at(self, naming, &positions)))
    }

    /// The states the [`Sema::find_best_path`] fold reaches at class `x`
    /// (not the declaring class), each with the first path suffix from `x`
    /// reaching it, as base-clause positions.
    #[allow(clippy::too_many_arguments, reason = "one recursive search's state")]
    fn path_states(
        &self,
        ec: &EffectiveContext,
        t: &Target,
        x: DeclId,
        init: PathState,
        depth: usize,
        memo: &mut FxHashMap<DeclId, PathStates>,
        cut: &mut bool,
    ) -> PathStates {
        if depth > MAX_DEPTH {
            *cut = true;
            return Vec::new();
        }
        if let Some(v) = memo.get(&x) {
            return v.clone();
        }
        let Some(bases) = class_bases(self, x) else { return Vec::new() };
        let cut_above = std::mem::replace(cut, false);
        let mut out: PathStates = Vec::new();
        for (k, (i, spec)) in bases.into_iter().enumerate() {
            let Some(c) = self.ast.types.as_record(spec.ty) else { continue };
            let below = if same_class(self, c, t.declaring) {
                vec![(init, Vec::new())]
            } else {
                self.path_states(ec, t, c, init, depth + 1, memo, cut)
            };
            for (st, suffix) in below {
                let next = self.path_step(ec, t, st, x, i);
                let mut p = Vec::with_capacity(suffix.len() + 1);
                p.push(k);
                p.extend(suffix);
                match out.iter_mut().find(|(s, _)| *s == next) {
                    Some(e) => {
                        if p < e.1 {
                            e.1 = p;
                        }
                    }
                    None => out.push((next, p)),
                }
            }
        }
        if !*cut {
            memo.insert(x, out.clone());
        }
        *cut |= cut_above;
        out
    }

    /// One step of the [`Sema::find_best_path`] fold: base-specifier
    /// `spec` of class `deriving`, after the steps below it left `st`.
    fn path_step(
        &self,
        ec: &EffectiveContext,
        t: &Target,
        st: PathState,
        deriving: DeclId,
        spec: u32,
    ) -> PathState {
        if st.done {
            return st;
        }
        if st.acc == Access::Private {
            return PathState { acc: Access::None, cleared: false, done: true };
        }
        let mut tt = *t;
        if st.cleared {
            tt.object = None;
        }
        let acc = max_access(st.acc, self.spec_access(deriving, spec));
        if self.has_access(ec, deriving, acc, &tt) {
            PathState { acc: Access::Public, cleared: true, done: false }
        } else {
            PathState { acc, cleared: st.cleared, done: false }
        }
    }

    /// clang `IsAccessible`.
    fn is_accessible(
        &self,
        ec: &EffectiveContext,
        t: &Target,
        naming: DeclId,
        unprivileged: Access,
    ) -> bool {
        // clang returns `AR_accessible` for every check under
        // `-fno-access-control`.
        if unprivileged == Access::Public || !self.access_control {
            return true;
        }
        if unprivileged != Access::None && self.has_access(ec, naming, unprivileged, t) {
            return true;
        }
        let mut tt = *t;
        let final_access = if t.member.is_some() {
            let mut fa = t.decl_access;
            if self.has_access(ec, t.declaring, fa, &tt) {
                fa = Access::Public;
                tt.object = None;
            }
            if same_class(self, t.declaring, naming) {
                return fa == Access::Public;
            }
            fa
        } else {
            Access::Public
        };
        self.find_best_path(ec, &tt, naming, final_access).is_some_and(|(a, _)| a == Access::Public)
    }

    /// The access of a member with access `decl` of class `declaring` as a
    /// member of `naming` without privileges ([class.access.base]/1; the
    /// most permissive path).
    fn unprivileged_access(&self, naming: DeclId, declaring: DeclId, decl: Access) -> Access {
        if same_class(self, naming, declaring) {
            return decl;
        }
        // A path's access is `merge_access` folded over its
        // base-specifiers, then the member's own access: the first
        // base-specifier's access, raised by each later one, and none once
        // a later one or the member is private. So the best path through a
        // class is found from the best suffix below it, and every class is
        // searched once (WP-3404).
        let tail = merge_access(Access::Public, decl);
        let Some(bases) = class_bases(self, naming) else { return Access::None };
        let mut memo = FxHashMap::default();
        let mut best = Access::None;
        for (i, spec) in bases {
            let Some(c) = self.ast.types.as_record(spec.ty) else { continue };
            let below = if same_class(self, c, declaring) {
                tail
            } else {
                self.suffix_access(c, declaring, tail, 1, &mut memo, &mut false)
            };
            // The first base-specifier is not merged: a private one is
            // still private, not none.
            let acc = max_access(self.spec_access(naming, i), below);
            if rank(acc) < rank(best) {
                best = acc;
            }
        }
        best
    }

    /// The most permissive access of the paths from `x` (not `declaring`)
    /// to `declaring` for [`Sema::unprivileged_access`], their first
    /// base-specifier merged like every later one; `tail` is the member's
    /// own access as merged at the end, `None` for no path.
    fn suffix_access(
        &self,
        x: DeclId,
        declaring: DeclId,
        tail: Access,
        depth: usize,
        memo: &mut FxHashMap<DeclId, Access>,
        cut: &mut bool,
    ) -> Access {
        if depth > MAX_DEPTH {
            *cut = true;
            return Access::None;
        }
        if let Some(&a) = memo.get(&x) {
            return a;
        }
        let Some(bases) = class_bases(self, x) else { return Access::None };
        let cut_above = std::mem::replace(cut, false);
        let mut best = Access::None;
        for (i, spec) in bases {
            let Some(c) = self.ast.types.as_record(spec.ty) else { continue };
            let below = if same_class(self, c, declaring) {
                tail
            } else {
                self.suffix_access(c, declaring, tail, depth + 1, memo, cut)
            };
            let acc = merge_access(below, self.spec_access(x, i));
            if rank(acc) < rank(best) {
                best = acc;
            }
        }
        if !*cut {
            memo.insert(x, best);
        }
        *cut |= cut_above;
        best
    }

    /// Whether member `found` (the declaration lookup found: a member or
    /// a using-shadow) named in class `naming` is accessible here,
    /// diagnosing it at `loc` if not ([class.access]). `object` is the
    /// class of the object expression of a member access (`None` for a
    /// qualified name without an object, as in `&C::m`).
    pub(crate) fn check_member_access(
        &mut self,
        found: DeclId,
        naming: DeclId,
        object: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        self.check_member_access_at(found, naming, object, loc, false, false, false)
    }

    /// [`Sema::check_member_access`] for a rebuilt `operator->` call during
    /// template instantiation: marks the diagnostic `per_instantiation`
    /// (spec/diag.md §7.4) so it is not suppressed by a definition-time
    /// error at the same `->` token, matching clang's rebuild.
    pub(crate) fn check_member_access_per_instantiation(
        &mut self,
        found: DeclId,
        naming: DeclId,
        object: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        self.check_member_access_at(found, naming, object, loc, false, false, true)
    }

    /// [`Sema::check_member_access`] for a check that may share its
    /// location with another one of a different member (a new-expression's
    /// `operator new` and `operator delete`): its error is never folded
    /// into an earlier one at the same location (spec/diag.md §7.4).
    pub(crate) fn check_member_access_distinct(
        &mut self,
        found: DeclId,
        naming: DeclId,
        loc: Loc,
    ) -> bool {
        self.check_member_access_at(found, naming, None, loc, true, false, false)
    }

    #[allow(clippy::too_many_arguments, reason = "internal member-access check options")]
    fn check_member_access_at(
        &mut self,
        found: DeclId,
        naming: DeclId,
        object: Option<DeclId>,
        loc: Loc,
        distinct: bool,
        reflected: bool,
        per_instantiation: bool,
    ) -> bool {
        // A public member named in its own class is accessible; through a
        // base its access is that along the path ([class.access.base]/1).
        let (decl_access, own_class) = match self.injected_class(found, naming) {
            Some(c) => (Access::Public, same_class(self, c, naming)),
            None => (
                self.ast.decls.get(found).misc().access(),
                self.declaring_class(found).is_some_and(|c| same_class(self, c, naming)),
            ),
        };
        if decl_access == Access::None || decl_access == Access::Public && own_class {
            return true;
        }
        self.access_checks = self.access_checks.wrapping_add(1);
        let repeat = distinct
            || self
                .inst
                .stack
                .frames
                .last()
                .is_some_and(|f| f.kind == crate::templ::stack::FrameKind::AliasTemplate);
        let check = AccessCheck {
            member: found,
            naming_class: naming,
            object_class: object,
            loc,
            repeat,
            reflected,
        };
        // Delayed only while still in the declaration's own context: a
        // class or function body (or lambda) inside the delayed region is
        // its own context (clang's `pushUndelayed`). So is a SFINAE
        // substitution the declaration triggers (deduction for an explicit
        // instantiation, a default template argument): its checks are
        // made now, in the template's context, as substitution failures
        // ([temp.spec.general]/6 exempts only the names written,
        // [temp.deduct.general]/8). Inside a function body, a template
        // instantiation that stays in the function's context (a file-context
        // alias template or variable-template declared type, WP-3956) cannot
        // gain friendship from the declaration and must run now so the
        // instantiation note is not lost when its frame pops.
        if !self.inst.stack.is_sfinae()
            && self.only_delayable_frames()
            && self.delayed_access_depth.last().is_some_and(|&(_, ctx, _)| {
                self.delayed_access_ctx_matches(ctx)
                    && (self.inst.stack.is_empty() || !self.kind_of(ctx).is_function())
            })
        {
            let seq = self.next_delayed_seq();
            self.delayed_access.push((seq, check));
            return true;
        }
        self.run_access_check_in(check, per_instantiation)
    }

    /// The access check of a name lookup `found` found by class member
    /// lookup ([class.access]/4: every name, including type names,
    /// nested-name-specifier components and template names), at `loc`.
    /// Nothing for a name not found in a class.
    pub(crate) fn check_found_access(&mut self, found: &crate::lookup::Found, loc: Loc) -> bool {
        let Some(naming) = found.naming else { return true };
        let Some(&via) = found.found.first().or(found.decls.first()) else { return true };
        self.check_member_access(via, naming, None, loc)
    }

    /// [`Sema::check_found_access`] of the operand of a reflect-expression
    /// (`^^C::m`, [expr.reflect]): without [class.protected]'s additional
    /// check, which constrains only an object expression or a pointer to
    /// member.
    pub(crate) fn check_reflected_access(
        &mut self,
        found: &crate::lookup::Found,
        loc: Loc,
    ) -> bool {
        let Some(naming) = found.naming else { return true };
        let Some(&via) = found.found.first().or(found.decls.first()) else { return true };
        self.check_member_access_at(via, naming, None, loc, false, true, false)
    }

    /// The access check of a type or template name `name` that
    /// [`Sema::classify_name`] classified as declaration `d` (after the
    /// nested-name-specifier naming `qualifier`, if any), when the parser
    /// commits to it ([class.access]/4; spec/sema-class.md §2.4). The
    /// lookup is redone only for a class member: it gives the naming
    /// class and the using-shadow the name was found through. A type
    /// name is also a use of its declaration ([dcl.attr.deprecated]/4,
    /// clang's `getTypeName` → `DiagnoseUseOfDecl`).
    pub fn check_type_name_access(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        d: DeclId,
        loc: Loc,
    ) {
        self.check_name_access_as(name, qualifier, d, loc, LookupKind::Ordinary);
        let injected = self.is_injected_class_name_use_as(name, qualifier, d, LookupKind::Ordinary);
        self.diagnose_type_name_use(d, loc, injected);
        self.note_pack_using_type_loc(d, loc);
    }

    /// A pack-expanded `using typename` member named as a type at `loc`:
    /// records `loc` as the written location of its type, where an
    /// instantiation to an empty pack is diagnosed (WP-4920).
    fn note_pack_using_type_loc(&mut self, d: DeclId, loc: Loc) {
        if self.kind_of(d) == DeclKind::UnresolvedUsingTypename
            && self.ast.using_qualifier(d).is_some_and(|nns| {
                self.ast.types.nns_flags(nns).contains(kiln_ast::types::TypeFlags::UNEXPANDED_PACK)
            })
            && let Some(ty) = self.ast.decls.get(d).ty()
        {
            let inner = self.ast.types.canonical(ty).without_quals();
            self.note_written_loc(crate::templ::written::WrittenKey::Type(inner), loc);
        }
    }

    /// [`Sema::check_type_name_access`] for a non-dependent
    /// `typename nested-name-specifier id` (`TagKeyword::Typename`, clang's
    /// `CheckTypenameType`): always access-checked, and diagnosed for
    /// deprecation/availability only at `-fclang-compat>=22` (clang 19 did
    /// not call `DiagnoseUseOfDecl` on a `typename`-qualified type).
    pub fn check_typename_type_name_access(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        d: DeclId,
        loc: Loc,
    ) {
        self.check_name_access_as(name, qualifier, d, loc, LookupKind::Ordinary);
        if self.clang_compat >= 22 {
            let injected =
                self.is_injected_class_name_use_as(name, qualifier, d, LookupKind::Ordinary);
            self.diagnose_type_name_use(d, loc, injected);
        }
        self.note_pack_using_type_loc(d, loc);
    }

    /// Whether the lookup of `name` with `kind` (qualified by `qualifier`,
    /// if any) found `d` via its injected-class-name ([class.pre]/2).
    pub(crate) fn is_injected_class_name_use_as(
        &self,
        name: Symbol,
        qualifier: Option<DeclId>,
        d: DeclId,
        kind: LookupKind,
    ) -> bool {
        if self.is_c()
            || !matches!(
                self.kind_of(d),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            )
        {
            return false;
        }
        if let Some(q) = qualifier {
            let q = self.type_name_qualifier(q);
            return matches!(
                self.kind_of(q),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            ) && self.injected_class(d, q).is_some();
        }
        if self
            .declarator_records
            .iter()
            .any(|r| r.friend && self.ast.decls.record(r.ctx).is_some())
        {
            let mut cur = Some(self.ctx);
            for _ in 0..256 {
                let Some(c) = cur else { return false };
                if matches!(
                    self.kind_of(c),
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                ) && self.injected_class(d, c).is_some()
                {
                    return true;
                }
                cur = self.ast.decls.get(c).ctx();
            }
            return false;
        }
        let in_injected_scope = self.scopes.walk().any(|(_, s)| {
            s.kind == crate::scope::ScopeKind::Record
                && s.entity.is_some_and(|c| self.injected_class(d, c).is_some())
        });
        if !in_injected_scope {
            return false;
        }
        let found = self.lookup_name_unrecorded(name, kind);
        found.decls.last().is_some_and(|&x| self.ast.first(x) == self.ast.first(d))
            && found.naming.is_some_and(|naming| self.injected_class(d, naming).is_some())
    }

    /// The access check of a qualified variable template name `C::v`
    /// before its `<args>` ([class.access]/4: the template name, not the
    /// specialization the template-id names), at `loc`.
    pub fn check_var_template_name_access(
        &mut self,
        name: Symbol,
        qualifier: DeclId,
        d: DeclId,
        loc: Loc,
    ) {
        self.check_name_access_as(name, Some(qualifier), d, loc, LookupKind::Ordinary);
    }

    /// The access check of class or alias template name `name`
    /// (classified as `d`, after the nested-name-specifier naming
    /// `qualifier`, if any) used as a template template argument or a
    /// template template parameter's default ([class.access]/4: the name
    /// is checked where it is written; clang `ParseTemplateTemplateArgument`
    /// → `LookupTemplateName`).
    pub fn check_template_name_access(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        d: DeclId,
        loc: Loc,
    ) {
        self.check_name_access_as(name, qualifier, d, loc, LookupKind::Ordinary);
    }

    /// [`Sema::check_type_name_access`] for a name `d` found by a lookup
    /// of kind `kind` (`Tag` for an elaborated-type-specifier).
    pub(crate) fn check_name_access_as(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        d: DeclId,
        loc: Loc,
        kind: LookupKind,
    ) {
        // A non-member is checked only as an injected-class-name found
        // in a class scope (through a base).
        if self.declaring_class(d).is_none()
            && (self.kind_of(d) != DeclKind::CXXRecord || !self.in_class_scope(qualifier))
        {
            return;
        }
        let qualifier = qualifier.map(|q| self.type_name_qualifier(q));
        if qualifier.is_some_and(|q| self.is_dependent_ctx(q)) {
            return;
        }
        // Fast path: a member of an enclosing class, named in that class
        // (unqualified or `C::m`), is accessible to its members.
        let owner = self.declaring_class(d).unwrap_or(d);
        if qualifier.is_none_or(|q| same_class(self, q, owner)) && self.encloses_ctx(owner) {
            return;
        }
        let found = match qualifier {
            Some(q) => self.lookup_qualified(q, name, kind),
            None => self.lookup_name(name, kind),
        };
        if found.decls.first().is_some_and(|&x| self.ast.first(x) == self.ast.first(d)) {
            self.check_found_access(&found, loc);
        }
    }

    /// The class whose injected-class-name `found` is, when it was found
    /// by a lookup in (a class derived from) `naming`: a public member of
    /// that class ([class.pre]/2), not of the class enclosing it.
    fn injected_class(&self, found: DeclId, naming: DeclId) -> Option<DeclId> {
        if !matches!(
            self.kind_of(found),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) {
            return None;
        }
        let def = self.ast.definition(found)?;
        let naming = self.ast.definition(naming).unwrap_or(naming);
        self.derived_inclusive(naming, def).then_some(def)
    }

    /// Whether class `c` is (or encloses) the current context.
    fn encloses_ctx(&self, c: DeclId) -> bool {
        let mut cur = Some(self.ctx);
        for _ in 0..256 {
            let Some(x) = cur else { return false };
            if self.kind_of(x) == DeclKind::CXXRecord && same_class(self, x, c) {
                return true;
            }
            cur = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// Whether a lookup qualified by `qualifier` (or unqualified, from
    /// the current context) searches a class scope.
    fn in_class_scope(&self, qualifier: Option<DeclId>) -> bool {
        if let Some(q) = qualifier {
            return self.kind_of(self.type_name_qualifier(q)) == DeclKind::CXXRecord;
        }
        let mut cur = Some(self.ctx);
        for _ in 0..256 {
            let Some(c) = cur else { return false };
            if self.kind_of(c) == DeclKind::CXXRecord {
                return true;
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    fn injected_target(&self, found: DeclId, naming: DeclId) -> Option<Target> {
        let declaring = self.injected_class(found, naming)?;
        Some(Target {
            member: Some(found),
            decl_access: Access::Public,
            declaring,
            instance_member: false,
            object: None,
        })
    }

    /// The access check of the members a member using-declarator names
    /// ([namespace.udecl]/19: each must be accessible), at `loc`. Nothing
    /// outside a class, for a dependent or non-class qualifier, or for
    /// inherited constructors.
    pub fn check_using_declarator_access(
        &mut self,
        qual: Option<crate::using::Qualifier>,
        name: kiln_ast::names::DeclName,
        loc: Loc,
    ) {
        let Some(q) = qual else { return };
        if self.kind_of(self.ctx) != DeclKind::CXXRecord
            || self.kind_of(q.ctx) != DeclKind::CXXRecord
            || self.is_dependent_ctx(q.ctx)
        {
            return;
        }
        let found = self.lookup_using_target(q.ctx, name);
        let Some(naming) = found.naming else { return };
        // clang names the members through an object of the current class
        // (`setBaseObjectType` in `BuildUsingDeclaration`), so a derived
        // class may redeclare a protected base member ([class.protected]).
        let object = Some(self.ast.first(self.ctx));
        for (i, &d) in found.decls.iter().enumerate() {
            // The qualifier's own injected-class-name names its
            // constructors ([class.qual]/2); a base's is a member of that
            // base, checked as one ([class.pre]/2, WP-5071).
            if self.kind_of(d) == DeclKind::CXXConstructor
                || self.injected_class(d, naming).is_some_and(|c| same_class(self, c, naming))
            {
                continue;
            }
            let via = found.found.get(i).copied().unwrap_or(d);
            self.check_member_access(via, naming, object, loc);
        }
    }

    fn member_target(&self, found: DeclId, object: Option<DeclId>) -> Option<Target> {
        let declaring = self.declaring_class(found)?;
        // A member function template is an instance member when its
        // pattern is ([class.protected]/1 applies to its specializations).
        let target = self.templated_or_self(self.ast.strip_shadow(found));
        let instance_member = self.is_instance_member(target);
        Some(Target {
            member: Some(found),
            decl_access: self.ast.decls.get(found).misc().access(),
            declaring,
            instance_member,
            object: object.filter(|_| instance_member),
        })
    }

    /// The entity whose instantiations replay a dependent check made in
    /// `ec` ([`Sema::replay_dependent_access`]): the innermost function or
    /// class, except a non-generic lambda's call operator and closure
    /// type, which are instantiated with their enclosing function
    /// (a generic lambda's call operator is instantiated on its own).
    fn dependent_access_key(&self, ec: &EffectiveContext) -> Option<DeclId> {
        let f = ec
            .functions
            .iter()
            .find(|&&g| !self.is_lambda_call_op(g) || self.ast.described_template(g).is_some());
        let r = || {
            ec.records
                .iter()
                .find(|&&r| self.ast.decls.record(r).is_none_or(|x| x.lambda.is_none()))
        };
        f.or_else(r).map(|&k| self.ast.first(k))
    }

    /// A non-static member other than an explicit object member function
    /// ([dcl.fct]/6): one whose address is a pointer to member.
    pub(crate) fn is_implicit_object_member(&self, d: DeclId) -> bool {
        self.is_instance_member(d) && !self.has_explicit_object(d)
    }

    /// A non-static data member or member function (clang
    /// `isCXXInstanceMember`).
    pub(crate) fn is_instance_member(&self, d: DeclId) -> bool {
        match self.ast.decls.get(d).kind() {
            DeclKind::Field | DeclKind::IndirectField => true,
            k if k.is_function() && k != DeclKind::Function => self
                .ast
                .decls
                .function(d)
                .is_some_and(|f| f.spec.storage() != kiln_ast::decl::FnStorage::Static),
            _ => false,
        }
    }

    /// Whether `c` checks a constructor or destructor an expression selects
    /// without naming it (`C(1)`, the end of a temporary;
    /// [`Sema::special_member_access_on`]). Such a member is never
    /// reflected in an alias template, so `repeat` with `reflected` stands
    /// for this; neither has its own effect then.
    fn is_selection(&self, c: &AccessCheck) -> bool {
        let special = [DeclKind::CXXConstructor, DeclKind::CXXDestructor];
        c.repeat && c.reflected && special.contains(&self.kind_of(c.member))
    }

    /// Whether selection `c` is of a [`HeldPart`], so that the class's or
    /// function's own instantiation does not check it: such a selection has
    /// no object class (any other has one).
    fn is_held(&self, c: &AccessCheck) -> bool {
        c.object_class.is_none() && self.is_selection(c)
    }

    /// Enters part `part` of a declaration in the current context; the
    /// result is for [`Sema::exit_held_part`].
    pub fn enter_held_part(&mut self, part: HeldPart) -> Option<(HeldPart, DeclId)> {
        let at = self.access_start();
        self.held_part.replace((part, at))
    }

    /// Leaves the part [`Sema::enter_held_part`] entered.
    pub fn exit_held_part(&mut self, saved: Option<(HeldPart, DeclId)>) {
        self.held_part = saved;
    }

    /// Opens a part that is formed once, in the pattern, and not in each
    /// instantiation, unless it is dependent: a template argument, a
    /// template parameter's default argument, an array bound, an
    /// alignment, an attribute's argument, a designator, the width of a
    /// `_BitInt`. A requires-expression in it keeps the pattern's answer
    /// for the constructors and destructors it selects
    /// (spec/sema-templates.md §4.8).
    pub fn enter_formed_once(&mut self) -> Option<DeclId> {
        let at = self.access_start();
        self.formed_once.replace(at)
    }

    /// Closes the part [`Sema::enter_formed_once`] opened.
    pub fn exit_formed_once(&mut self, saved: Option<DeclId>) {
        self.formed_once = saved;
    }

    /// The [`HeldPart`] being parsed that check `c`, deferred to entity
    /// `key`, belongs to: only for a selection, and not in a body within
    /// the part with an instantiation of its own.
    fn held_part_of(&mut self, c: &AccessCheck, key: Option<DeclId>) -> Option<HeldPart> {
        let (part, at) = self.held_part.filter(|_| self.is_selection(c))?;
        let ec = self.effective_context_at(at);
        (self.dependent_access_key(&ec) == key).then_some(part)
    }

    /// The part of a cast that each instantiation builds again
    /// ([`HeldPart::Rebuilt`]); in a constraint it is the constraint's.
    pub(crate) fn enter_rebuilt_cast(&mut self) -> Option<(HeldPart, DeclId)> {
        let part = match self.held_part.map(|h| h.0) {
            None | Some(HeldPart::Deferred) => HeldPart::Rebuilt { constraint: false },
            Some(part) if self.requires_body_ctx().is_some() => part,
            Some(HeldPart::Placeholder | HeldPart::Rebuilt { constraint: false }) => {
                HeldPart::Rebuilt { constraint: false }
            }
            Some(_) => HeldPart::Rebuilt { constraint: true },
        };
        self.enter_held_part(part)
    }

    /// The number of checks recorded for the class being defined, a mark
    /// for [`Sema::hold_declarator_selections`].
    pub fn selection_mark(&self) -> usize {
        self.dependent_access.get(&self.ast.first(self.ctx)).map_or(0, Vec::len)
    }

    /// Holds the selections recorded since `mark`
    /// ([`Sema::selection_mark`]), in the return type or declarator of a
    /// member function that is no template: they are the function's
    /// ([`Sema::held_checks_of`]), not its class's.
    pub fn hold_declarator_selections(&mut self, mark: usize) {
        let k = self.ast.first(self.ctx);
        let Some(mut checks) = self.dependent_access.remove(&k) else { return };
        let mut index = self.held_index.remove(&k).unwrap_or_default();
        for (i, c) in checks.iter_mut().enumerate().skip(mark) {
            if self.is_selection(c) && !self.is_held(c) {
                c.object_class = None;
                if i < index.seen {
                    index.insert(self.diags.sm().token_place(c.loc), i);
                }
            }
        }
        self.held_index.insert(k, index);
        self.dependent_access.insert(k, checks);
    }

    /// The held selections in the tokens `lo..=hi` of a declaration in
    /// context `ctx` (a pattern's). A recorded check does not name its
    /// clause, so its place among the tokens stands for it, in the order
    /// that holds across macro expansions ([`SourceManager::token_order`]).
    fn held_checks(&mut self, ctx: Option<DeclId>, lo: Loc, hi: Loc) -> Vec<AccessCheck> {
        let Some(ctx) = ctx.filter(|_| !self.dependent_access.is_empty()) else {
            return Vec::new();
        };
        let ec = self.effective_context_at(ctx);
        let Some(key) = self.dependent_access_key(&ec) else { return Vec::new() };
        let sm = self.diags.sm();
        if !lo.is_valid() || !sm.token_places_differ() || !self.dependent_access.contains_key(&key)
        {
            return Vec::new();
        }
        let mut index = self.held_index.remove(&key).unwrap_or_default();
        let all = &self.dependent_access[&key];
        for (i, c) in all.iter().enumerate().skip(index.seen) {
            if self.is_held(c) {
                index.insert(sm.token_place(c.loc), i);
            }
        }
        index.seen = all.len();
        let found = index.between(&sm.token_place(lo), &sm.token_place(hi));
        debug_assert!(
            found.iter().copied().eq((0..all.len())
                .filter(|&i| self.is_held(&all[i]) && sm.token_in(all[i].loc, lo, hi))),
            "the index of held selections misses one"
        );
        let checks = found.into_iter().map(|i| self.released(all[i])).collect();
        self.held_index.insert(key, index);
        checks
    }

    /// Check `c` as it is run: a held one with the object class of any
    /// other selection.
    fn released(&self, c: AccessCheck) -> AccessCheck {
        let object_class = if self.is_held(&c) { Some(c.naming_class) } else { c.object_class };
        AccessCheck { object_class, ..c }
    }

    /// Enters an atomic constraint of `entity` for its substitution; the
    /// result is for [`Sema::exit_held_part`]. The atoms of a concept are
    /// those of the constraint that names it.
    pub(crate) fn enter_atom(&mut self, entity: DeclId) -> Option<(HeldPart, DeclId)> {
        let saved = self.held_part;
        let pattern = self.inst.concepts.member_constraints.get(&entity).map_or(entity, |m| m.0);
        let kind = self.kind_of(entity);
        let function = self.constraint_access_unchecked(entity);
        // A class's partial specialization, not a variable's.
        let partial =
            self.ast.partial_spec_info(entity).is_some() && self.ast.decls.record(entity).is_some();
        // A member that is no template, defined outside its class.
        let outside =
            !function && kind.is_function() && self.ast.latest(pattern) != self.ast.first(pattern);
        if partial || outside || function && self.diags.clang_compat() >= 22 {
            self.enter_held_part(HeldPart::Unchecked);
        } else if function {
            self.enter_held_part(HeldPart::Constraint);
        } else if kind != DeclKind::Concept {
            self.held_part = None;
        }
        saved
    }

    /// Whether `entity` is a function template other than a lambda's: clang
    /// 22 substitutes its constraints without checking their selections
    /// again. clang 19 checks them; kiln does not at that level either.
    pub(crate) fn constraint_access_unchecked(&self, entity: DeclId) -> bool {
        self.ast
            .template_info(entity)
            .and_then(|i| i.pattern)
            .is_some_and(|p| self.kind_of(p).is_function() && self.lambda_of_call_op(p).is_none())
    }

    /// Re-runs, while atomic constraint `e` of `entity` is substituted,
    /// the held selections in it: whether all passed
    /// ([temp.constr.atomic]/3). For a function, a lambda, and a class,
    /// variable or alias template
    /// ([`Sema::constraint_access_unchecked`]).
    /// `concept_id`: `e` is one. At level 22 a function's or alias
    /// template's is not checked, as clang 22 forms its arguments once.
    pub(crate) fn replay_constraint_access(
        &mut self,
        entity: DeclId,
        e: ExprId,
        concept_id: bool,
    ) -> bool {
        let pattern = self.inst.concepts.member_constraints.get(&entity).map_or(entity, |m| m.0);
        let kind = self.kind_of(pattern);
        let once = kind == DeclKind::TypeAliasTemplate
            || kind.is_function() && self.lambda_of_call_op(pattern).is_none();
        if concept_id && once && self.diags.clang_compat() >= 22 {
            return true;
        }
        if kind == DeclKind::Concept
            || self.constraint_access_unchecked(entity)
            || self.ast.template_info(pattern).is_none() && !kind.is_function()
        {
            return true;
        }
        let ctx = self.ast.decls.get(pattern).ctx();
        let checks = self.held_checks(ctx, self.begin_loc(e), self.expr_end_loc(e));
        let saved = self.requires_access_replay.replace(false);
        let ok = checks.into_iter().all(|c| self.run_access_check(c));
        self.requires_access_replay = saved;
        ok
    }

    /// Records check `c`, passed only speculatively in `ec`, for each
    /// instantiation.
    fn defer_access(&mut self, ec: &EffectiveContext, c: AccessCheck) {
        // In a requires-expression's requirements the check is redone, as
        // a substitution failure, wherever the requires-expression is
        // evaluated: never as a hard error of the enclosing entity (clang's
        // dependent diagnostics of the `RequiresExprBodyDecl`).
        if let Some(again) = self.requires_access_replay.as_mut() {
            *again = true;
        } else if let Some(body) = self.requires_body_ctx() {
            let key = self.dependent_access_key(ec);
            if self.is_selection(&c) && self.keeps_pattern_answer(body, key) {
                return;
            }
            let part = self.held_part_of(&c, key);
            let held = matches!(part, Some(HeldPart::Constraint | HeldPart::Unchecked));
            self.push_deferred(body, c, held);
        } else if let Some(k) = self.dependent_access_key(ec) {
            // The body of a lambda in a constraint is not in its immediate
            // context (clang: an error of the program). Not checked again.
            if self.in_constraint_lambda(ec, &c) {
                return;
            }
            let function = self.kind_of(k).is_function();
            let held = match self.held_part_of(&c, Some(k)) {
                Some(HeldPart::Rebuilt { .. }) if !function => return,
                Some(HeldPart::Deferred) => !function,
                None | Some(HeldPart::Placeholder | HeldPart::Rebuilt { constraint: false }) => {
                    false
                }
                Some(_) => true,
            };
            self.push_deferred(k, c, held);
        }
    }

    /// Whether selection `c`, made in `ec`, is in the body of a lambda
    /// written in the constraint being parsed.
    fn in_constraint_lambda(&mut self, ec: &EffectiveContext, c: &AccessCheck) -> bool {
        let Some((HeldPart::Constraint | HeldPart::Rebuilt { constraint: true }, at)) =
            self.held_part.filter(|_| self.is_selection(c))
        else {
            return false;
        };
        let Some(&f) = ec.functions.first().filter(|&&f| self.is_lambda_call_op(f)) else {
            return false;
        };
        !self.effective_context_at(at).functions.contains(&f)
    }

    /// Whether requires-expression body `body`, whose access key is `key`,
    /// keeps the answer of the pattern for a selected constructor or
    /// destructor: one in what the pattern forms once
    /// ([`Sema::enter_formed_once`]) or in another requires-expression.
    fn keeps_pattern_answer(&mut self, body: DeclId, key: Option<DeclId>) -> bool {
        if let Some(at) = self.formed_once {
            let ec = self.effective_context_at(at);
            if self.dependent_access_key(&ec) == key {
                return true;
            }
        }
        let outer = self.ast.decls.get(body).ctx();
        outer.is_some_and(|c| self.requires_body_of(c).is_some())
    }

    /// Records `c` for the instantiation of `key`, `held` or not
    /// ([`Sema::is_held`]).
    fn push_deferred(&mut self, key: DeclId, c: AccessCheck, held: bool) {
        let c = AccessCheck { object_class: c.object_class.filter(|_| !held), ..c };
        self.dependent_access.entry(key).or_default().push(c);
    }

    /// The functions and classes with a check that waits for their
    /// instantiation, and the functions around a local one. Not the bodies
    /// of requires-expressions ([`Sema::requires_access_pending`]).
    pub(crate) fn dependent_access_hosts(&self) -> kiln_source::fx::FxHashSet<DeclId> {
        let mut hosts = kiln_source::fx::FxHashSet::default();
        for (&k, _) in self.dependent_access.iter().filter(|(_, v)| !v.is_empty()) {
            if self.kind_of(k) == DeclKind::RequiresExprBody {
                continue;
            }
            hosts.insert(k);
            let mut cur = self.ast.decls.get(k).ctx();
            while let Some(c) = cur {
                if self.kind_of(c).is_function() {
                    hosts.insert(self.ast.first(c));
                }
                cur = self.ast.decls.get(c).ctx();
            }
        }
        hosts
    }

    fn run_access_check(&mut self, c: AccessCheck) -> bool {
        self.run_access_check_in(c, false)
    }

    fn run_access_check_in(&mut self, c: AccessCheck, per_instantiation: bool) -> bool {
        let selection = self.is_selection(&c);
        let t = self.injected_target(c.member, c.naming_class);
        let Some(mut t) = t.or_else(|| self.member_target(c.member, c.object_class)) else {
            return true;
        };
        if c.reflected && !selection {
            t.instance_member = false;
        }
        let naming = self.ast.definition(c.naming_class).unwrap_or(c.naming_class);
        let ec = self.effective_context();
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        self.speculative_friend.set(false);
        if self.is_accessible(&ec, &t, naming, unpriv) {
            // Accepted in a pattern only because its class may
            // instantiate to a befriended specialization: re-checked in
            // each instantiation of the innermost function or class
            // ([`Sema::replay_dependent_access`]).
            if self.speculative_friend.take() {
                self.defer_access(&ec, c);
            }
            return true;
        }
        // Not repeated by the replay of a check the instantiation redid.
        let key = self.dependent_access_key(&ec);
        if let Some(k) = key
            && !self.access_failed.insert((c.member, c.loc, k))
            && self.replaying_access
        {
            return false;
        }
        let name = self.decl_name(c.member);
        let prot = u8::from(unpriv == Access::Protected);
        let ty = self.ty_arg(self.tag_type(t.declaring));
        let ctor = self.kind_of(c.member) == DeclKind::CXXConstructor;
        // [`Sema::special_member_access_on`]'s texts, of an expression the
        // instantiation shares with its pattern.
        let msg = match selection {
            true if ctor => self.diag(DiagId::sema_access_ctor, c.loc).arg(prot).arg(ty),
            true => self.diag(DiagId::sema_temp_dtor_access, c.loc).arg(ty).arg(prot),
            false => self.diag(DiagId::sema_access_member, c.loc).arg(name).arg(prot).arg(ty),
        };
        let msg = self.access_path_notes(msg, &ec, &t, naming);
        let msg = if c.repeat && !selection {
            msg.allow_duplicate()
        } else if per_instantiation {
            msg.per_instantiation()
        } else {
            msg
        };
        self.emit(msg);
        false
    }

    /// [class.friend]/10 with [class.access]/4: a friend declaration that
    /// redeclares member function `member` (`friend void A::f();`) names
    /// it, so it must be accessible from the befriending class (clang
    /// `CheckFriendAccess`: a redeclaration lookup, so no inheritance path
    /// and no instance context). Reported at the friend's declarator-id
    /// `loc` with clang's "friend function ... is a private member of"
    /// and the access-path notes; never delayed.
    pub(crate) fn check_friend_access(&mut self, member: DeclId, loc: Loc) -> bool {
        self.check_friend_access_noted(member, loc, None)
    }

    /// [`Sema::check_friend_access`] for a function template
    /// specialization the friend declaration itself names (`friend void
    /// A::f(int);` deducing `A::f<int>`): clang reports the private
    /// member as declared at the friend (`note_at`), whose declaration is
    /// the specialization's first one it sees.
    pub(crate) fn check_friend_access_noted(
        &mut self,
        member: DeclId,
        loc: Loc,
        note_at: Option<Loc>,
    ) -> bool {
        let first = self.ast.first(member);
        let decl_access = self.ast.decls.get(first).misc().access();
        if matches!(decl_access, Access::Public | Access::None) || !self.access_control {
            return true;
        }
        let Some(declaring) = self.declaring_class(first) else { return true };
        let instance_member = self.is_instance_member(self.templated_or_self(first));
        let t =
            Target { member: Some(first), decl_access, declaring, instance_member, object: None };
        let naming = self.ast.definition(declaring).unwrap_or(declaring);
        let ec = self.effective_context();
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        self.speculative_friend.set(false);
        if self.is_accessible(&ec, &t, naming, unpriv) {
            // Accepted in a pattern only because it may instantiate to a
            // befriended specialization: each instantiation of the friend
            // checks again.
            self.speculative_friend.set(false);
            return true;
        }
        let name = self.decl_name(first);
        let msg = self
            .diag(DiagId::sema_access_friend_function, loc)
            .arg(name)
            .arg(u8::from(unpriv == Access::Protected))
            .arg(self.ty_arg(self.tag_type(t.declaring)));
        let msg = match note_at {
            Some(at) if decl_access == Access::Private => {
                self.direct_access_notes_at(msg, &ec, &t, first, naming, Some(at))
            }
            _ => self.access_path_notes(msg, &ec, &t, naming),
        };
        self.emit(msg);
        false
    }

    /// The access check of a use of special member `m` of class `naming`
    /// from the current context (spec/sema-class.md §4.8; clang
    /// `CheckDestructorAccess` / `CheckConstructorAccess`): `None` if it
    /// is accessible, else the error `mk(protected)` with clang's
    /// access-path notes.
    pub(crate) fn special_member_access(
        &mut self,
        m: DeclId,
        naming: DeclId,
        mk: impl FnOnce(&Self, bool) -> Diag,
    ) -> Option<Diag> {
        self.special_member_access_on(m, naming, naming, mk)
    }

    /// [`Sema::special_member_access`] with the [class.protected] object
    /// class `object`: the derived class an inherited constructor
    /// constructs ([namespace.udecl]/19; clang `CheckConstructorAccess`
    /// takes the `ConstructorUsingShadowDecl`'s class).
    pub(crate) fn special_member_access_on(
        &mut self,
        m: DeclId,
        naming: DeclId,
        object: DeclId,
        mk: impl FnOnce(&Self, bool) -> Diag,
    ) -> Option<Diag> {
        let naming = self.ast.definition(naming).unwrap_or(naming);
        let object = self.ast.definition(object).unwrap_or(object);
        let t = self.member_target(m, Some(object))?;
        let ec = self.effective_context();
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        self.speculative_friend.set(false);
        let accessible = self.is_accessible(&ec, &t, naming, unpriv);
        if accessible && !self.speculative_friend.take() {
            return None;
        }
        // Accepted only speculatively: checked again in each instantiation,
        // which may share the expression and not come here
        // ([`Sema::run_access_check_in`] words the error then).
        let msg = mk(self, unpriv == Access::Protected);
        let loc = msg.loc();
        if accessible {
            let c = AccessCheck {
                member: m,
                naming_class: naming,
                object_class: Some(object),
                loc,
                repeat: true,
                reflected: true,
            };
            self.defer_access(&ec, c);
            return None;
        }
        // Not repeated by the replay.
        if let Some(k) = self.dependent_access_key(&ec) {
            self.access_failed.insert((m, loc, k));
        }
        Some(self.access_path_notes(msg, &ec, &t, naming))
    }

    /// clang `isMemberAccessibleForDeletion` for a defaulted comparison's
    /// subobject comparison: the operator function `found`, a member
    /// named in class `naming` (the subobject's class) through an object
    /// of class `object`, as from the context `from`
    /// ([class.compare.default]/2, spec/sema-class.md §4.12). `None` if
    /// accessible, else `mk(protected)` with the access-path notes.
    pub(crate) fn cmp_member_access(
        &mut self,
        found: DeclId,
        naming: DeclId,
        object: DeclId,
        from: DeclId,
        mk: impl FnOnce(&Self, bool) -> Diag,
    ) -> Option<Diag> {
        let naming = self.ast.definition(naming).unwrap_or(naming);
        let t = self.member_target(found, Some(self.ast.first(object)))?;
        let ec = self.effective_context_at(from);
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        if self.is_accessible(&ec, &t, naming, unpriv) {
            return None;
        }
        let msg = mk(self, unpriv == Access::Protected);
        Some(self.access_path_notes(msg, &ec, &t, naming))
    }

    /// clang `CheckConstructorAccess` for constructor `m` of a base class
    /// (`base`) or member subobject initialized by the constructor being
    /// defined (the current context): a base class constructor is named
    /// with the derived class as the object class (clang's `ObjectClass`
    /// for `EK_Base`), so a protected one is accessible; a member's with
    /// its own class. `None` if accessible, else `mk(protected)` with the
    /// access-path notes.
    pub(crate) fn subobject_member_access(
        &mut self,
        m: DeclId,
        base: bool,
        mk: impl FnOnce(&Self, bool) -> Diag,
    ) -> Option<Diag> {
        let declaring = self.declaring_class(m)?;
        let declaring = self.ast.definition(declaring).unwrap_or(declaring);
        let ec = self.effective_context();
        let object = if base { ec.records.first().copied() } else { Some(declaring) };
        let t = self.member_target(m, object)?;
        let unpriv = self.unprivileged_access(declaring, t.declaring, t.decl_access);
        if self.is_accessible(&ec, &t, declaring, unpriv) {
            return None;
        }
        let msg = mk(self, unpriv == Access::Protected);
        Some(self.access_path_notes(msg, &ec, &t, declaring))
    }

    /// Whether special member `m` of the class of a subobject is
    /// accessible from a member of class `from` (clang
    /// `SpecialMemberDeletionInfo::isAccessible`, [class.default.ctor]/2,
    /// [class.copy.ctor]/10): for a base class subobject (`base`) its
    /// members are named through an object of the derived class `from`;
    /// for a member subobject, through an object of its own class.
    pub(crate) fn special_accessible_from(&mut self, m: DeclId, from: DeclId, base: bool) -> bool {
        let Some(declaring) = self.declaring_class(m) else { return true };
        let declaring = self.ast.definition(declaring).unwrap_or(declaring);
        let object = if base { Some(self.ast.first(from)) } else { Some(declaring) };
        let Some(t) = self.member_target(m, object) else { return true };
        let ec = self.effective_context_at(from);
        let unpriv = self.unprivileged_access(declaring, t.declaring, t.decl_access);
        self.is_accessible(&ec, &t, declaring, unpriv)
    }

    /// Whether static member `found`, named in class `naming`, is
    /// accessible from context `from`, without diagnosing (clang
    /// `CheckAllocationAccess` with diagnostics suppressed, as
    /// `ShouldDeleteSpecialMember` calls `FindDeallocationFunction`).
    pub(crate) fn member_accessible_from(
        &mut self,
        found: DeclId,
        naming: DeclId,
        from: DeclId,
    ) -> bool {
        let naming = self.ast.definition(naming).unwrap_or(naming);
        let Some(t) = self.member_target(found, None) else { return true };
        let ec = self.effective_context_at(from);
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        self.is_accessible(&ec, &t, naming, unpriv)
    }

    /// Whether a conversion from `derived` to its base class `base` along
    /// `path` is accessible ([conv.ptr]/3, [class.access.base]/4),
    /// diagnosing `cannot cast 'D' to its private base class 'B'` at
    /// `loc` if not. `derived_ty`/`base_ty` are the class types as the
    /// conversion names them.
    pub(crate) fn check_base_access(
        &mut self,
        derived_ty: QualType,
        base_ty: QualType,
        path: &BasePath,
        loc: Loc,
    ) -> bool {
        if self.cast_ignores_base_access {
            return true;
        }
        self.check_base_access_impl(derived_ty, base_ty, path, loc, BaseUse::Conversion)
    }

    /// [`Self::check_base_access`] for a base-to-derived conversion
    /// (clang `err_downcast_from_inaccessible_base`): `cannot cast private
    /// base class 'B' to 'D'`. `derived_ty` and `base_ty` name the classes
    /// as for a derived-to-base conversion.
    pub(crate) fn check_downcast_base_access(
        &mut self,
        derived_ty: QualType,
        base_ty: QualType,
        path: &BasePath,
        loc: Loc,
    ) -> bool {
        if self.cast_ignores_base_access {
            return true;
        }
        self.check_base_access_impl(derived_ty, base_ty, path, loc, BaseUse::Downcast)
    }

    /// [`Self::check_base_access`] for a covariant return type
    /// ([class.virtual]/8): `invalid covariant return for virtual
    /// function: 'B' is a private base class of 'D'` (WP-078a).
    pub(crate) fn check_covariant_base_access(
        &mut self,
        derived_ty: QualType,
        base_ty: QualType,
        path: &BasePath,
        loc: Loc,
    ) -> bool {
        self.check_base_access_impl(derived_ty, base_ty, path, loc, BaseUse::Covariant)
    }

    /// [`Self::check_base_access`] for the explicit object parameter of
    /// a lambda with captures ([expr.prim.lambda.closure]/5): `invalid
    /// explicit object parameter type 'D' in lambda with capture; the type
    /// must derive publicly from the lambda`.
    pub(crate) fn check_lambda_object_base_access(
        &mut self,
        derived_ty: QualType,
        base_ty: QualType,
        path: &BasePath,
        loc: Loc,
    ) -> bool {
        self.check_base_access_impl(derived_ty, base_ty, path, loc, BaseUse::LambdaObject)
    }

    /// clang `MarkVirtualBaseDestructorsReferenced`: the destructor `dtor`
    /// of virtual base `vb` of `class` (one that is not a direct base) is
    /// named with `class` as the object class, and must be reachable
    /// through an accessible path from `class` ([class.dtor]/13,
    /// [class.access.base]/4): `inherited virtual base class 'B' has
    /// private destructor` at the class name. Returns whether it is
    /// accessible.
    pub(crate) fn check_vbase_dtor_access(
        &mut self,
        dtor: DeclId,
        vb: DeclId,
        class: DeclId,
    ) -> bool {
        let loc = self.ast.decls.get(class).loc();
        let cty = self.tag_type(class);
        let vty = self.tag_type(vb);
        let msg = self.special_member_access_on(dtor, vb, class, |s, prot| {
            s.diag(DiagId::sema_access_dtor_vbase, loc).arg(s.ty_arg(vty)).arg(u8::from(prot))
        });
        // Every virtual base is reported at the class name, and again by
        // each implicit special member that marks them (as clang does).
        if let Some(msg) = msg {
            self.emit(msg.allow_duplicate());
            return false;
        }
        let Some(path) = base_paths(self, class, vb).into_iter().next() else { return true };
        self.check_base_access_impl(cty, vty, &path, loc, BaseUse::DtorVbase)
    }

    fn check_base_access_impl(
        &mut self,
        derived_ty: QualType,
        base_ty: QualType,
        path: &BasePath,
        loc: Loc,
        usage: BaseUse,
    ) -> bool {
        if !self.access_control {
            return true;
        }
        let Some(derived) = self.ast.types.as_record(self.ast.types.canonical(derived_ty)) else {
            return true;
        };
        let Some(&base) = path.classes.last() else { return true };
        let derived = self.ast.definition(derived).unwrap_or(derived);
        let mut acc = Access::Public;
        for (j, &s) in path.specs.iter().enumerate() {
            let b = self.spec_access(Self::deriving_class(derived, path, j), s);
            acc = if j == 0 { b } else { merge_access(acc, b) };
        }
        if acc == Access::Public {
            return true;
        }
        let t = Target {
            member: None,
            decl_access: Access::Public,
            declaring: base,
            instance_member: false,
            object: None,
        };
        let ec = self.effective_context();
        if self.is_accessible(&ec, &t, derived, acc) {
            return true;
        }
        let msg = match usage {
            BaseUse::Covariant => self
                .diag(DiagId::sema_covariant_return_inaccessible, loc)
                .arg(self.ty_arg(base_ty))
                .arg(u8::from(acc == Access::Protected))
                .arg(self.ty_arg(derived_ty)),
            BaseUse::Conversion => self
                .diag(DiagId::sema_access_base_conv, loc)
                .arg(self.ty_arg(derived_ty))
                .arg(u8::from(acc == Access::Protected))
                .arg(self.ty_arg(base_ty)),
            BaseUse::Downcast => self
                .diag(DiagId::sema_access_base_downcast, loc)
                .arg(u8::from(acc == Access::Protected))
                .arg(self.ty_arg(base_ty))
                .arg(self.ty_arg(derived_ty)),
            BaseUse::LambdaObject => self
                .diag(DiagId::sema_explicit_object_lambda_capture_type, loc)
                .arg(self.ty_arg(derived_ty))
                .arg(1u8),
            BaseUse::DtorVbase => self
                .diag(DiagId::sema_access_dtor_vbase, loc)
                .arg(self.ty_arg(base_ty))
                .arg(u8::from(acc == Access::Protected)),
        };
        let msg = self.access_path_notes(msg, &ec, &t, derived);
        self.emit(if usage == BaseUse::DtorVbase { msg.allow_duplicate() } else { msg });
        false
    }

    /// clang `DiagnoseAccessPath`: the notes explaining why `t` is
    /// inaccessible as a member of `naming`.
    fn access_path_notes(
        &self,
        msg: Diag,
        ec: &EffectiveContext,
        t: &Target,
        naming: DeclId,
    ) -> Diag {
        let mut tt = *t;
        let mut so_far = Access::Public;
        if let Some(m) = t.member {
            so_far = t.decl_access;
            if self.has_access(ec, t.declaring, so_far, &tt) {
                so_far = Access::Public;
                tt.object = None;
            } else if so_far == Access::Private || same_class(self, t.declaring, naming) {
                return self.direct_access_notes(msg, ec, &tt, m, naming);
            }
        }
        let Some((_, path)) = self.find_best_path(ec, &tt, naming, so_far) else { return msg };
        let mut constraining: Option<usize> = None;
        for j in (0..path.specs.len()).rev() {
            if matches!(so_far, Access::None | Access::Private) {
                break;
            }
            let deriving = Self::deriving_class(naming, &path, j);
            let ba = self.spec_access(deriving, path.specs[j]);
            if rank(ba) > rank(so_far) {
                constraining = Some(j);
                so_far = ba;
            }
            if self.has_access(ec, deriving, so_far, &tt) {
                so_far = Access::Public;
                tt.object = None;
                constraining = None;
            }
            if so_far == Access::Private {
                break;
            }
        }
        let Some(j) = constraining else {
            return match t.member {
                Some(m) => self.direct_access_notes(msg, ec, &tt, m, naming),
                None => msg,
            };
        };
        let spec = *self.ast.decls.base_spec(path.specs[j]);
        let deriving = Self::deriving_class(naming, &path, j);
        let protected = u8::from(self.base_access(deriving, spec.access) == Access::Protected);
        let implicit = u8::from(spec.access == Access::None);
        let note = if t.member.is_some() || j + 1 != path.specs.len() {
            self.diag(DiagId::note_access_constrained_by_path, spec.loc)
                .arg(implicit)
                .arg(protected)
        } else if implicit == 1 {
            self.diag(DiagId::note_access_implicit, spec.loc).arg(protected)
        } else {
            self.diag(DiagId::note_access_declared, spec.loc).arg(protected)
        };
        let msg = msg.with_note(note);
        match t.member {
            Some(m) => {
                let ml = self.ast.decls.get(self.ast.first(m)).loc();
                msg.with_note(self.diag(DiagId::note_access_member_declared, ml))
            }
            None => msg,
        }
    }

    /// clang `diagnoseBadDirectAccess`: `declared private here` (or the
    /// [class.protected] explanation).
    fn direct_access_notes(
        &self,
        msg: Diag,
        ec: &EffectiveContext,
        t: &Target,
        m: DeclId,
        naming: DeclId,
    ) -> Diag {
        self.direct_access_notes_at(msg, ec, t, m, naming, None)
    }

    /// [`Sema::direct_access_notes`], the note at `at` when given.
    fn direct_access_notes_at(
        &self,
        msg: Diag,
        ec: &EffectiveContext,
        t: &Target,
        m: DeclId,
        naming: DeclId,
        at: Option<Loc>,
    ) -> Diag {
        let first = self.ast.first(m);
        // clang locates an alias template at its `using` keyword.
        let loc = (self.kind_of(first) == DeclKind::TypeAliasTemplate)
            .then(|| self.ast.template_info(first).and_then(|i| i.pattern))
            .flatten()
            .and_then(|p| self.templ.alias_using_loc.get(&p).copied())
            .unwrap_or_else(|| self.ast.decls.get(first).loc());
        let loc = at.unwrap_or(loc);
        if t.decl_access == Access::Protected
            && let Some(note) = self.protected_note(ec, t, naming, loc)
        {
            return msg.with_note(note);
        }
        let mut implicit = true;
        // Noted at a redeclaration outside the class (a friend), clang
        // finds no member before it: any access-specifier counts.
        let child = if at.is_some() { None } else { self.immediate_child(first, t.declaring) };
        for c in self.ast.decls.members(t.declaring) {
            if Some(c) == child {
                break;
            }
            if self.ast.decls.get(c).kind() == DeclKind::AccessSpec {
                implicit = false;
                break;
            }
        }
        let protected = u8::from(t.decl_access == Access::Protected);
        let id = if implicit { DiagId::note_access_implicit } else { DiagId::note_access_declared };
        msg.with_note(self.diag(id, loc).arg(protected))
    }

    /// The member of `class` that declares (or is) `d`: an enumerator's
    /// enumeration.
    fn immediate_child(&self, d: DeclId, class: DeclId) -> Option<DeclId> {
        let mut cur = d;
        for _ in 0..64 {
            let ctx = self.ast.decls.lexical_ctx(cur)?;
            if same_class(self, ctx, class) {
                return Some(cur);
            }
            cur = ctx;
        }
        None
    }

    /// clang `TryDiagnoseProtectedAccess`.
    fn protected_note(
        &self,
        ec: &EffectiveContext,
        t: &Target,
        naming: DeclId,
        loc: Loc,
    ) -> Option<Diag> {
        if !t.instance_member {
            return None;
        }
        for &r in &ec.records {
            if !self.derived_inclusive(r, naming) {
                continue;
            }
            match t.object {
                None => {
                    if same_class(self, naming, r) {
                        continue;
                    }
                    return Some(
                        self.diag(DiagId::note_access_protected_noobject, loc)
                            .arg(self.ty_arg(self.tag_type(r))),
                    );
                }
                Some(ic) => {
                    if self.derived_inclusive(ic, r) {
                        continue;
                    }
                    // clang: a special diagnostic for constructors and
                    // destructors (and constructor templates).
                    let m = t.member.map(|m| self.ast.strip_shadow(m));
                    let m = m.map(|m| match self.kind_of(m) {
                        DeclKind::FunctionTemplate => self.pattern_of(m).unwrap_or(m),
                        _ => m,
                    });
                    let k = m.map(|m| self.kind_of(m));
                    if matches!(k, Some(DeclKind::CXXConstructor | DeclKind::CXXDestructor)) {
                        let dtor = k == Some(DeclKind::CXXDestructor);
                        return Some(
                            self.diag(DiagId::note_access_protected_restricted_ctordtor, loc)
                                .arg(u8::from(dtor)),
                        );
                    }
                    return Some(
                        self.diag(DiagId::note_access_protected_object, loc)
                            .arg(self.ty_arg(self.tag_type(r))),
                    );
                }
            }
        }
        None
    }

    /// Re-runs, in `inst` (an instantiated class or member function), the
    /// access checks of its pattern `pattern` that relied on a befriended
    /// specialization (spec/sema-templates.md §4.8; clang
    /// `PerformDependentDiagnostics`).
    pub(crate) fn replay_dependent_access(&mut self, pattern: DeclId, inst: DeclId) {
        let mut checks = self.held_checks_of(pattern);
        if let Some(own) = self.dependent_access.get(&self.ast.first(pattern)) {
            checks.extend(own.iter().filter(|c| !self.is_held(c)));
        }
        if checks.is_empty() {
            return;
        }
        let saved = (self.ctx, self.initializing.take());
        self.ctx = self.ast.definition(inst).unwrap_or(inst);
        self.replaying_access = true;
        let records = self.effective_context().records;
        for mut c in checks {
            // The object class was the pattern's own (`*this` in a member
            // of a class template, the class of a member using-declaration):
            // substituted like clang's `BaseObjectType`, it is the
            // instantiated class ([temp.dep.type], [class.protected]).
            if let Some(o) = c.object_class {
                c.object_class = Some(self.instantiated_record(o, &records).unwrap_or(o));
            }
            self.run_access_check(c);
        }
        self.replaying_access = false;
        (self.ctx, self.initializing) = saved;
    }

    /// The held selections in the declaration of `f`, a member function's
    /// pattern: its definition's instantiation checks them, as clang's
    /// dependent diagnostics of the function. Not those of a member of a
    /// local class, which the enclosing function's instantiation makes
    /// whether its constraint is satisfied or not.
    fn held_checks_of(&mut self, f: DeclId) -> Vec<AccessCheck> {
        let n = self.ast.decls.get(f);
        let ctx = n.ctx().filter(|&c| self.dependent_access.contains_key(&self.ast.first(c)));
        let Some(body) = self.ast.decls.function(f).and_then(|x| x.body).filter(|_| ctx.is_some())
        else {
            return Vec::new();
        };
        let mut lo = self.type_spec_locs.get(&f).copied().unwrap_or_else(|| n.loc());
        let mut clauses = vec![self.ast.templates.trailing_requires.get(f).copied()];
        if let Some(i) = self.ast.described_template(f).and_then(|t| self.ast.template_info(t)) {
            let head = self.ast.templates.param_list(i.params);
            if head.template_loc.is_valid() {
                lo = head.template_loc;
            }
            clauses.push(head.requires);
        }
        let mut checks = self.held_checks(ctx, lo, self.stmt_begin_loc(body));
        // clang 19 does not check a constructor's constraint again here. It
        // does for other members, which kiln leaves out at that level.
        if self.diags.clang_compat() < 22 {
            let sm = self.diags.sm();
            let place = |l: Loc| sm.token_place(l);
            let clauses: Vec<_> = clauses
                .into_iter()
                .flatten()
                .map(|e| (self.begin_loc(e), self.expr_end_loc(e)))
                .filter(|x| x.0.is_valid())
                .map(|(lo, hi)| place(lo)..=place(hi))
                .collect();
            checks.retain(|c| {
                let at = place(c.loc);
                !clauses.iter().any(|x| x.contains(&at))
            });
        }
        checks
    }

    /// The `RequiresExprBody` of the innermost requires-expression whose
    /// requirements are being formed in the current context, if no
    /// function or class lies between them.
    fn requires_body_ctx(&self) -> Option<DeclId> {
        self.requires_body_of(self.access_ctx.unwrap_or(self.ctx))
    }

    /// [`Sema::requires_body_ctx`] for context `start`.
    fn requires_body_of(&self, start: DeclId) -> Option<DeclId> {
        let mut cur = Some(start);
        for _ in 0..10_000 {
            let c = cur?;
            match self.kind_of(c) {
                DeclKind::RequiresExprBody => return Some(c),
                DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::TranslationUnit
                | DeclKind::Namespace => return None,
                k if k.is_function() => return None,
                _ => cur = self.ast.decls.get(c).ctx(),
            }
        }
        None
    }

    /// Whether a requires-expression with body `body` must wait for an
    /// instantiation: a check in its requirements passed only on a
    /// speculative friend grant or dependent base.
    pub(crate) fn requires_access_pending(&self, body: DeclId) -> bool {
        self.dependent_access.contains_key(&body)
    }

    /// [`Sema::requires_access_pending`] for a check other than one of a
    /// selected constructor or destructor: the value is not known either.
    pub(crate) fn requires_value_pending(&self, body: DeclId) -> bool {
        let checks = self.dependent_access.get(&body);
        checks.is_some_and(|v| v.iter().any(|c| !self.is_selection(c)))
    }

    /// Re-runs, where a requires-expression with body `body` is
    /// substituted and evaluated, the access checks of its requirements
    /// that its pattern passed only speculatively ([expr.prim.req.general]/5,
    /// spec/sema-templates.md §4.8). Called inside the requirement's
    /// SFINAE frame, so a failure is a substitution failure. `None` when
    /// one still passes only speculatively (a partial substitution); else
    /// whether all passed.
    pub(crate) fn replay_requires_access(&mut self, body: DeclId) -> Option<bool> {
        let Some(mut checks) = self.dependent_access.get(&body).cloned() else {
            return Some(true);
        };
        // Those written in the constraint itself, not in what it uses.
        if self.held_part.is_some_and(|h| h.0 == HeldPart::Unchecked) {
            checks.retain(|c| !self.is_held(c));
        }
        let records = self.effective_context().records;
        let saved = self.requires_access_replay.replace(false);
        let mut ok = true;
        for c in checks {
            let mut c = self.released(c);
            if let Some(o) = c.object_class {
                c.object_class = Some(self.instantiated_record(o, &records).unwrap_or(o));
            }
            if !self.run_access_check(c) {
                ok = false;
                break;
            }
        }
        let again = std::mem::replace(&mut self.requires_access_replay, saved);
        if ok && again == Some(true) { None } else { Some(ok) }
    }

    /// The record of `records` (an instantiation's effective context)
    /// that is `o` or was instantiated from `o`, a class template's
    /// pattern or a member class of one.
    fn instantiated_record(&self, o: DeclId, records: &[DeclId]) -> Option<DeclId> {
        let o = self.ast.first(o);
        let tmpl = self.ast.redecls_of(o).find_map(|x| self.ast.described_template(x));
        records.iter().copied().find(|&r| {
            same_class(self, r, o)
                || self.ast.instantiated_from(r).is_some_and(|p| self.ast.first(p) == o)
                || tmpl.is_some_and(|t| {
                    self.ast
                        .spec_info(r)
                        .is_some_and(|(_, i)| self.ast.first(i.template) == self.ast.first(t))
                })
        })
    }

    /// Makes the instantiations of `new` (a generic lambda's call
    /// operator rebuilt from `pattern`) replay `pattern`'s dependent
    /// access checks.
    pub(crate) fn copy_dependent_access(&mut self, pattern: DeclId, new: DeclId) {
        let (p, n) = (self.ast.first(pattern), self.ast.first(new));
        if p == n {
            return;
        }
        if let Some(checks) = self.dependent_access.get(&p).cloned() {
            self.dependent_access.entry(n).or_default().extend(checks);
        }
    }

    /// Next monotonic sequence number shared by delayed access checks and
    /// delayed deprecation warnings so interleaved entries flush in
    /// recording order (clang's single `ParsingDeclRAIIObject` pool).
    pub(crate) fn next_delayed_seq(&mut self) -> u64 {
        let s = self.delayed_diag_seq;
        self.delayed_diag_seq = s.wrapping_add(1);
        s
    }

    /// Opens a delay point for a variable initializer (clang's
    /// `ParsingDeclRAIIObject` stays active across the initializer, so
    /// initializer errors like arity diagnostics precede delayed access
    /// checks). Always non-exempt ([temp.spec.general]/6 exempts only the
    /// declarator, not the initializer) and leaves deprecation delay points
    /// untouched (managed by [`Sema::begin_delayed_init_deprecation`]).
    pub fn begin_delayed_init_access(&mut self) -> usize {
        let level = self.delayed_access_depth.len();
        self.delayed_access_depth.push((self.delayed_access.len(), self.ctx, false));
        level
    }

    /// Closes paired initializer deprecation and access delay points in a
    /// single recording-order pass (matching clang's single
    /// `ParsingDeclRAIIObject` pool).
    pub fn end_delayed_init_diagnostics(
        &mut self,
        depr_level: Option<usize>,
        access_level: Option<usize>,
        decl: Option<DeclId>,
    ) {
        let (deprs, check_outer_init) = match depr_level {
            Some(level) => {
                let mut check_outer = true;
                let mut held = Vec::new();
                while self.depr_points.len() > level {
                    let l = self.depr_points.len();
                    let popped = self.depr_points.pop();
                    check_outer = popped.is_none_or(|(_, _, v)| v.is_none());
                    held.extend(self.take_delayed_deprecations(l, decl));
                }
                self.module_drop_declarator_uses(level);
                (held, check_outer)
            }
            None => (Vec::new(), true),
        };
        let mut checks = Vec::new();
        if let Some(level) = access_level {
            while self.delayed_access_depth.len() > level {
                let Some((start, _, exempt)) = self.delayed_access_depth.pop() else { break };
                let start = start.min(self.delayed_access.len());
                let drained = self.delayed_access.drain(start..);
                if !exempt {
                    checks.extend(drained);
                }
            }
        }
        self.emit_merged_delayed(deprs, check_outer_init, checks, decl);
    }

    /// Emits delayed deprecation warnings and delayed access checks in
    /// recording order (with deprecation before access when both share a
    /// source location, matching clang's `DiagnoseUseOfDecl` before
    /// `CheckLookupAccess`).
    fn emit_merged_delayed(
        &mut self,
        deprs: Vec<(Diag, bool, u64)>,
        check_outer_init: bool,
        checks: Vec<(u64, AccessCheck)>,
        decl: Option<DeclId>,
    ) {
        let at = decl.unwrap_or(self.ctx);
        let access_ctx = decl.map(|d| self.access_context_of(d));
        let mut deprs = deprs.into_iter().peekable();
        let mut checks = checks.into_iter().peekable();
        loop {
            match (deprs.peek(), checks.peek()) {
                (Some((d, _, dseq)), Some((aseq, c))) => {
                    if d.loc() == c.loc || dseq < aseq {
                        let (d, unavail, _) = deprs.next().expect("peeked");
                        self.emit_delayed_deprecation(d, unavail, at, check_outer_init);
                    } else {
                        let (_, c) = checks.next().expect("peeked");
                        let saved = self.ctx;
                        if let Some(ctx) = access_ctx {
                            self.ctx = ctx;
                        }
                        self.run_access_check(c);
                        self.ctx = saved;
                    }
                }
                (Some(_), None) => {
                    for (d, unavail, _) in deprs {
                        self.emit_delayed_deprecation(d, unavail, at, check_outer_init);
                    }
                    break;
                }
                (None, Some(_)) => {
                    let saved = self.ctx;
                    if let Some(ctx) = access_ctx {
                        self.ctx = ctx;
                    }
                    for (_, c) in checks {
                        self.run_access_check(c);
                    }
                    self.ctx = saved;
                    break;
                }
                (None, None) => break,
            }
        }
    }

    /// Whether the current access context is `target`, walking past enclosing
    /// lambda bodies (which do not open an undelayed access scope in clang,
    /// whereas local classes, nested non-lambda functions, and
    /// requires-expression bodies check access immediately).
    fn delayed_access_ctx_matches(&self, target: DeclId) -> bool {
        let mut cur = self.access_start();
        for _ in 0..4096 {
            if cur == target {
                return true;
            }
            if let Some(l) = self.ast.call_op_lambda(cur) {
                let closure = self.ast.exprs.lambdas.get(l).closure;
                let Some(parent) = self.ast.decls.get(closure).ctx() else { return false };
                cur = parent;
            } else {
                return false;
            }
        }
        false
    }

    /// Opens a delay point: access checks until the matching
    /// [`Sema::end_delayed_access`] wait for the declaration they belong
    /// to ([class.access]/7, spec/sema-class.md §2.4). For the parser,
    /// around a member declaration's decl-specifiers and declarator.
    pub fn begin_delayed_access(&mut self) {
        self.begin_delayed_access_with_fn_depr(false);
    }

    /// Like [`Sema::begin_delayed_access`], controlling whether the paired
    /// deprecation delay point also delays when `self.ctx` is a function.
    pub fn begin_delayed_access_with_fn_depr(&mut self, delay_in_fn: bool) {
        let exempt = std::mem::take(&mut self.exempt_next_delay);
        self.delayed_access_depth.push((self.delayed_access.len(), self.ctx, exempt));
        self.begin_delayed_deprecation_with(delay_in_fn);
    }

    /// Makes the next delay point drop its checks instead of running
    /// them: the names in the decl-specifiers and declarator of an
    /// explicit instantiation or explicit specialization are not access
    /// checked ([temp.spec.general]/6; clang's `SuppressAccessChecks`).
    /// Its function body, initializer, base-clause and
    /// member-specification are checked as usual. `false` withdraws an
    /// unused request.
    pub fn exempt_next_delayed_access(&mut self, exempt: bool) {
        self.exempt_next_delay = exempt;
    }

    /// The number of open delay points, for
    /// [`Sema::end_delayed_access_to`].
    pub fn delayed_access_level(&self) -> usize {
        self.delayed_access_depth.len()
    }

    /// Closes the delay points opened above `level` (none if they were
    /// already closed), running their checks as
    /// [`Sema::end_delayed_access`] does.
    pub fn end_delayed_access_to(&mut self, level: usize, decl: Option<DeclId>) {
        while self.delayed_access_depth.len() > level {
            self.end_delayed_access(decl);
        }
    }

    /// Closes the delay points opened above `level` without running
    /// their checks: `drop` discards them (the template arguments of a
    /// partial or explicit specialization's class-head; [temp.spec.general]/6,
    /// [temp.spec.partial.general]/10); otherwise they join the enclosing
    /// delay point (clang's `redelay`), or run now if there is none.
    pub fn end_delayed_access_to_enclosing(&mut self, level: usize, drop: bool) {
        let mut start = None;
        let popped = self.delayed_access_depth.len().saturating_sub(level);
        while self.delayed_access_depth.len() > level {
            start = self.delayed_access_depth.pop().map(|(s, _, _)| s);
        }
        self.pop_delayed_deprecations(popped, drop);
        let Some(start) = start else { return };
        if drop {
            self.delayed_access.truncate(start.min(self.delayed_access.len()));
        } else if self.delayed_access_depth.is_empty() {
            self.run_delayed_access(start, false, None);
        }
    }

    /// Closes the delay points opened above `level`, discarding their held
    /// deprecation/availability warnings while running their delayed access
    /// checks in the current context (namespace-scope alias templates:
    /// standard `[class.access]/1`, `/4` checks run while Clang's uncompleted
    /// `ParsingTemplateParams` pool drops delayed deprecations).
    pub fn end_delayed_access_drop_deprecation_to(&mut self, level: usize) {
        while self.delayed_access_depth.len() > level {
            let Some((start, _, exempt)) = self.delayed_access_depth.pop() else { break };
            self.pop_delayed_deprecations(1, true);
            self.run_delayed_access(start, exempt, None);
        }
    }

    /// Closes the innermost delay point, running its checks in the
    /// context of `decl` (the declaration they belong to; `None` runs
    /// them in the current context).
    pub fn end_delayed_access(&mut self, decl: Option<DeclId>) {
        let Some((start, _, exempt)) = self.delayed_access_depth.pop() else { return };
        let start = start.min(self.delayed_access.len());
        let drained: Vec<(u64, AccessCheck)> = self.delayed_access.drain(start..).collect();
        let checks = if exempt { Vec::new() } else { drained };
        let (deprs, check_outer_init) = if let Some(popped) = self.depr_points.pop() {
            let level = self.depr_points.len();
            let check_outer = popped.2.is_none();
            let held = self.take_delayed_deprecations(level + 1, decl);
            self.module_drop_declarator_uses(level);
            (held, check_outer)
        } else {
            (Vec::new(), true)
        };
        self.emit_merged_delayed(deprs, check_outer_init, checks, decl);
    }

    /// Runs (or, `exempt`, drops) the delayed access checks from `start`
    /// on in the context of `decl`.
    fn run_delayed_access(&mut self, start: usize, exempt: bool, decl: Option<DeclId>) {
        let start = start.min(self.delayed_access.len());
        let checks: Vec<(u64, AccessCheck)> = self.delayed_access.drain(start..).collect();
        if checks.is_empty() || exempt {
            return;
        }
        let saved = self.ctx;
        if let Some(d) = decl {
            self.ctx = self.access_context_of(d);
        }
        for (_, c) in checks {
            self.run_access_check(c);
        }
        self.ctx = saved;
    }

    /// The context whose access a declaration's own names are checked in:
    /// a function or class is its own context; a friend declaration is in
    /// the befriending class; anything else its semantic context — except
    /// a block-scope declaration inside a GNU statement expression in a
    /// local class's default member initializer or member default argument,
    /// which [`Sema::block_decl_ctx`] parents in the enclosing function
    /// while access remains in the local class (`self.ctx`; WP-2474).
    fn access_context_of(&self, d: DeclId) -> DeclId {
        let n = self.ast.decls.get(d);
        if n.misc().friend() != FriendKind::None {
            return self.ast.decls.lexical_ctx(d).unwrap_or(self.ctx);
        }
        if n.kind() == DeclKind::Friend {
            return n.ctx().unwrap_or(self.ctx);
        }
        if n.kind().is_function() || n.kind() == DeclKind::CXXRecord {
            return d;
        }
        if kiln_ast::templates::is_template_kind(n.kind())
            && let Some(p) = self.pattern_of(d)
        {
            return self.access_context_of(p);
        }
        let ctx = n.ctx().unwrap_or(self.ctx);
        if ctx != self.ctx && ctx == self.block_decl_ctx() {
            return self.ctx;
        }
        ctx
    }

    /// Points `s` at context `from`, recomputing its effective context
    /// only when `from` changed (reflection access queries, WP-478: a
    /// loop over one class's members allocates nothing per call).
    pub(crate) fn set_access_scope(&mut self, s: &mut AccessScope, from: DeclId) {
        if s.from == Some(from) {
            return;
        }
        let ec = self.effective_context_at(from);
        s.ec.records.clone_from(&ec.records);
        s.ec.functions.clone_from(&ec.functions);
        s.ec.member_friends.clone_from(&ec.member_friends);
        s.from = Some(from);
    }

    /// Whether member `found` named in class `naming` is accessible from
    /// the context `s` was set to ([`Self::set_access_scope`]; P2996R13
    /// [meta.reflection.access.queries]). A non-static member is checked
    /// as if named through an object of class `naming` ([class.protected],
    /// as GCC 16.1 does).
    pub(crate) fn member_accessible_in(
        &self,
        s: &AccessScope,
        found: DeclId,
        naming: DeclId,
    ) -> bool {
        let naming = self.ast.definition(naming).unwrap_or(naming);
        let Some(t) = self.member_target(found, Some(naming)) else { return true };
        let unpriv = self.unprivileged_access(naming, t.declaring, t.decl_access);
        self.is_accessible(&s.ec, &t, naming, unpriv)
    }

    /// Whether the base class `base` named by base-specifier `spec` of
    /// `derived` is accessible, as a base of `naming` (`derived` or a
    /// class derived from it), from the context `s` was set to
    /// ([class.access.base]/4).
    pub(crate) fn base_accessible_in(
        &self,
        s: &AccessScope,
        naming: DeclId,
        derived: DeclId,
        spec: u32,
        base: DeclId,
    ) -> bool {
        let naming = self.ast.definition(naming).unwrap_or(naming);
        let derived = self.ast.definition(derived).unwrap_or(derived);
        let acc = if same_class(self, naming, derived) {
            self.spec_access(derived, spec)
        } else {
            self.unprivileged_access(naming, base, Access::Public)
        };
        if acc == Access::Public {
            return true;
        }
        let t = Target {
            member: None,
            decl_access: Access::Public,
            declaring: base,
            instance_member: false,
            object: None,
        };
        self.is_accessible(&s.ec, &t, naming, acc)
    }
}

/// A reusable effective context for repeated access checks from one
/// point ([`Sema::set_access_scope`]).
#[derive(kiln_snap::Snap)]
pub(crate) struct AccessScope {
    ec: EffectiveContext,
    from: Option<DeclId>,
}

impl Default for AccessScope {
    fn default() -> Self {
        let ec = EffectiveContext {
            records: Vec::new(),
            functions: Vec::new(),
            member_friends: Vec::new(),
        };
        Self { ec, from: None }
    }
}

/// What a derived-to-base access check is for (the diagnostic it gives).
#[derive(Copy, Clone, PartialEq, Eq)]
enum BaseUse {
    /// A derived-to-base conversion ([conv.ptr]/3).
    Conversion,
    /// A base-to-derived conversion: `static_cast` of a pointer or
    /// reference to a base ([expr.static.cast]/2,11), or a pointer to
    /// member of a base converted to one of the derived class ([conv.mem]/2).
    Downcast,
    /// A covariant return type ([class.virtual]/8).
    Covariant,
    /// A lambda's explicit object parameter ([expr.prim.lambda.closure]/5).
    LambdaObject,
    /// The destructor of an inherited virtual base ([class.dtor]/13).
    DtorVbase,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::decl::{BaseSpec, DefinitionBits, TagKind};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{TargetTypes, TypeContext};
    use kiln_ast::written_refs::DependentBaseAnswer::{No, Unknown, Yes};
    use kiln_ast::{Ast, DeclHead, DeclId};
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_source::{Loc, SourceManager, symbol::Interner};

    use super::{Access, Sema};

    /// A class: at depth 1 the pattern of a class template, whose type is
    /// not dependent, at depth 2 a class in one, whose type is.
    fn declared(s: &mut Sema<'_, '_>) -> DeclId {
        s.ast.templates.pattern_next = s.ast.templates.dependent_depth == 1;
        let head = DeclHead::new(s.ast.tu, DeclName::EMPTY, Loc::INVALID);
        s.builder().record(head, TagKind::Struct, None)
    }

    fn opened(s: &mut Sema<'_, '_>, bases: &[DeclId]) -> DeclId {
        let c = declared(s);
        s.builder().begin_record_definition(c).unwrap();
        let specs: Vec<BaseSpec> = bases
            .iter()
            .map(|&b| BaseSpec {
                ty: s.ast.decls.get(b).ty().unwrap(),
                loc: Loc::INVALID,
                is_virtual: false,
                access: Access::Public,
                pack_expansion: false,
            })
            .collect();
        s.ast.decls.set_bases(c, &specs, &mut s.ast.lists).unwrap();
        c
    }

    fn class(s: &mut Sema<'_, '_>, bases: &[DeclId]) -> DeclId {
        let c = opened(s, bases);
        s.builder().complete_record_definition(c, DefinitionBits::COMPLETE);
        c
    }

    /// The answer where a base further up is not known (spec/ast.md
    /// §18.16.9, WP-5764): it is never `No`, and a dependent base beside it
    /// is `Yes` in either order. No source gives a base like that: a base is
    /// complete, or its type is dependent.
    #[test]
    fn dependent_base_answer_reads_every_base() {
        let sm = SourceManager::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = TargetTypes::default();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.clone()));
        let mut sema = Sema::new(ast, &engine, target);
        let s = &mut sema;
        s.ast.templates.dependent_depth = 2;
        let member = class(s, &[]);
        s.ast.templates.dependent_depth = 1;
        let plain = class(s, &[]);
        let undefined = declared(s);
        let open = opened(s, &[]);
        let ty = |s: &Sema<'_, '_>, c| s.ast.decls.get(c).ty().unwrap();
        assert!(s.is_dependent_type(ty(s, member)));
        assert!(!s.is_dependent_type(ty(s, plain)) && !s.is_dependent_type(ty(s, undefined)));

        for (base, want) in [(plain, No), (member, Yes), (undefined, Unknown), (open, Unknown)] {
            let one = class(s, &[base]);
            let two = class(s, &[plain, one]);
            assert_eq!(s.dependent_base_answer(one, 0), want);
            assert_eq!(s.dependent_base_answer(two, 0), want);
            for bases in [[one, member], [member, one]] {
                let both = class(s, &bases);
                assert_eq!(s.dependent_base_answer(both, 0), Yes);
            }
        }
        assert_eq!(s.dependent_base_answer(plain, 0), No);
        assert_eq!(s.dependent_base_answer(undefined, 0), Unknown);
        assert_eq!(s.dependent_base_answer(open, 0), Unknown);
        let open_dependent = opened(s, &[member]);
        assert_eq!(s.dependent_base_answer(open_dependent, 0), Yes);
        let invalid = class(s, &[]);
        s.ast.decls.set_flags(invalid, kiln_ast::decl::DeclFlags::INVALID);
        assert_eq!(s.dependent_base_answer(invalid, 0), Unknown);

        let mut chain = plain;
        for _ in 0..70 {
            chain = class(s, &[chain]);
        }
        assert_eq!(s.dependent_base_answer(chain, 0), Unknown);
        s.ast.templates.dependent_depth = 0;
        let concrete = class(s, &[]);
        assert_eq!(s.dependent_base_answer(concrete, 0), No);
    }
}
