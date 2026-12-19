//! View-aware friend binding on the finished unit (spec/ast.md §23.8, WP-4001).
//!
//! [`FriendView::binding`] answers, for a `Friend` declaration of the unit,
//! a counterfactual namespace view ([`NsCounterfactual`]), and an optional
//! hypothetical qualifier ([`AsIf`]), what entity that friend declaration
//! binds in every program the view stands for (each added declaration pasted
//! anywhere in an opening of its destination, each removed one deleted).
//!
//! Stage 1 (1a + 1b) covers four accept arms for non-template classes
//! (including classes with closed, bound base hierarchies via rule K′,
//! `+C:K-bases`):
//! - **F0** (`+F:F0`): frozen prefix before the edit front (any non-dependent
//!   non-introducing friend row with a bound entity);
//! - **U** (`+F:U-bound`, `+F:U-introduces`): unqualified non-template
//!   function friend matched by canonical parameter-type-list;
//! - **UT∅** (`+F:UT0`): unqualified friend function template when no
//!   function template of the same name stands in its exact namespace;
//! - **QF** (`+F:QF-bound`, `+F:QF-notfound`): namespace-qualified
//!   non-template function friend, both as written and under `as_if`.
//!
//! Every other form or uncertain case is refused with [`FriendRefusal`],
//! carrying the exact tally rule name (including rule K′'s `-C:K-base-name`,
//! `-C:K-base-open`, `-C:K-base-found`, and `-C:K-using` apart from `-C:K`)
//! for retry on the exact path.
#![warn(missing_docs)]

use std::collections::HashSet;

use kiln_source::Span;
use kiln_source::symbol::Symbol;

use crate::Ast;
use crate::decl::{DeclKind, FriendTarget};
use crate::friend_form::{FriendBindingRule, FriendFormAnswer, FriendFormFlags, FriendFormKind};
use crate::ids::DeclId;
use crate::names::DeclName;
use crate::ns_lookup::{
    Friends, NsCounterfactual, NsHow, NsRef, NsViewError, StableOpts, View, fn_has_default_arg,
    is_friend_decl, rule as ns_rule, semantic_namespace, step, tally,
};
use crate::types::Nns;

/// Accept arms of [`FriendView::binding`] in stage 1a, by [`crate::ns_lookup::view_tally`] name.
pub(crate) mod arm {
    /// F0: frozen prefix before the edit front.
    pub const F0: &str = "+F:F0";
    /// U: unqualified function friend matched to an existing entity.
    pub const U_BOUND: &str = "+F:U-bound";
    /// U: unqualified function friend introducing a new entity.
    pub const U_INTRODUCES: &str = "+F:U-introduces";
    /// UT∅: unqualified friend function template with no same-name template in N′.
    pub const UT0: &str = "+F:UT0";
    /// QF: namespace-qualified function friend matched to an existing entity.
    pub const QF_BOUND: &str = "+F:QF-bound";
    /// QF: namespace-qualified function friend matching nothing.
    pub const QF_NOTFOUND: &str = "+F:QF-notfound";
}

/// Refusal rule names specific to [`FriendView::binding`].
pub(crate) mod why {
    /// Not a valid `Friend` declaration.
    pub const NOT_FRIEND: &str = "-F:not-friend";
    /// View creates or re-homes a namespace (stage 1a does not model layout edits).
    pub const LAYOUT: &str = "-F:layout";
    /// Friend form not carried (module image), or missing extents / written-reference table.
    pub const IMAGE: &str = "-F:image";
    /// Class around the friend is templated or (in) a specialization, or row is dependent.
    pub const TEMPLATED: &str = "-F:templated";
    /// Friend of a local class.
    pub const LOCAL: &str = "-F:local";
    /// Friend or candidate has C language linkage (`extern "C"`).
    pub const LINKAGE: &str = "-F:linkage";
    /// Searched namespace holds a block-scope `extern` declaration of the name.
    pub const BLOCK_EXTERN: &str = "-F:block-extern";
    /// Enclosing class was removed from the view or added without removal.
    pub const REMOVED: &str = "-F:removed";
    /// Enclosing class was only partially moved (a non-friend redeclaration left behind).
    pub const PARTIAL_MOVE: &str = "-F:partial-move";
    /// Added class in the searched namespace could not be walked completely.
    pub const UNREAD: &str = "-F:unread";
    /// Friend is a type friend (`friend D;`, `friend class D;`; stage 3).
    pub const TYPE_FRIEND: &str = "-F:type-friend";
    /// Friend is a class or class-template friend (stage 3).
    pub const CLASS_FRIEND: &str = "-F:class-friend";
    /// Friend names a class member (`A::m`, constructor, destructor, conversion; stage 4).
    pub const MEMBER_FRIEND: &str = "-F:member-friend";
    /// Friend is a function template-id (`g<>(...)`, `Q::g<A>(...)`; stage 2).
    pub const TEMPLATE_ID: &str = "-F:template-id";
    /// Unhandled friend declaration form.
    pub const UNSUPPORTED_FORM: &str = "-F:unsupported-form";
    /// Qualifier (as written or `as_if`) cannot be resolved to a unique namespace.
    pub const QUALIFIER: &str = "-F:qualifier";
    /// Searched namespace holds a using-declaration of the name.
    pub const USING: &str = "-F:using";
    /// Searched namespace holds a function template of the name (UT∅ / QF P4).
    pub const TEMPLATE_CANDIDATE: &str = "-F:template-candidate";
    /// A candidate function in the searched namespace is not `ConflictClass::Plain`.
    pub const CANDIDATE: &str = "-F:candidate";
    /// Searched exact namespace holds a non-function, non-tag declaration of the name.
    pub const NON_FUNCTION: &str = "-F:non-function";
    /// Two or more distinct namespaces in Q′'s inline set hold matching functions (P2).
    pub const INLINE_AMBIGUOUS: &str = "-F:inline-ambiguous";
    /// Matching candidate has a different canonical return type.
    pub const RETURN_TYPE: &str = "-F:return-type";
    /// Unqualified name after a qualified declarator-id may be shadowed or
    /// rebound in the qualifier's declarator scope (`[dcl.meaning]`).
    pub const Q_NAME: &str = "-F:q-name";
}

/// The stage 1a accept arms of [`FriendView::binding`] counted in
/// [`crate::ns_lookup::view_tally`]. For the differential harness coverage gate.
#[doc(hidden)]
pub const FRIEND_ARMS_1A: &[&str] =
    &[arm::F0, arm::U_BOUND, arm::U_INTRODUCES, arm::UT0, arm::QF_BOUND, arm::QF_NOTFOUND];

/// A hypothetical qualifier `Q::` applied to a friend declarator's name,
/// spelled as a tooling client would write it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AsIf<'p> {
    /// Leading `::` (global scope).
    pub global: bool,
    /// Namespace components, outermost first.
    pub path: &'p [Symbol],
}

/// Whether the bound entity is guaranteed to be declared before the friend
/// declaration in every program the counterfactual view stands for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BeforeFriend {
    /// Declared before the friend in every program the view stands for.
    Yes,
    /// Depends on where added declarations are pasted. Never means a
    /// different entity: for introducing forms the friend's entity is still
    /// `entity` in every program (only `FriendBinding::introduces` may be
    /// true); for non-introducing forms it binds `entity` or binds nothing.
    Depends,
}

/// What [`FriendView::binding`] answers for a friend declaration under a view.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FriendAnswer {
    /// The friend's entity has a declaration other than this friend's own.
    Bound {
        /// The lookup rule selected by the friend form.
        rule: FriendBindingRule,
        /// One declaration of the entity in P (kept by identity, moved by its
        /// pasted copy): the latest ordinary one, else the earliest other
        /// friend's. When `specialization` is true, the primary template.
        entity: DeclId,
        /// True when `entity` is the template whose specialization is
        /// befriended.
        specialization: bool,
        /// Whether `entity` is guaranteed to precede the friend.
        declared_before: BeforeFriend,
        /// The namespace the bound entity belongs to in the view.
        ns: NsRef,
    },
    /// No other declaration of the friend's entity exists in any program the
    /// view stands for.
    Introduces {
        /// The lookup rule selected by the friend form.
        rule: FriendBindingRule,
        /// The namespace into which the friend introduces the entity.
        ns: NsRef,
    },
    /// Candidate template superset left unranked (stage 2).
    Found {
        /// The lookup rule selected by the friend form.
        rule: FriendBindingRule,
        /// Candidate primary templates.
        templates: Vec<DeclId>,
        /// True when `templates` equals the exact lookup candidate set.
        exact: bool,
    },
    /// Non-introducing friend matches nothing.
    NotFound,
    /// Friend lookup is ambiguous among these declarations.
    Ambiguous(Vec<DeclId>),
}

/// Refusal from [`FriendView::binding`]: retry on the exact path.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FriendRefusal {
    /// The tally rule name describing why the view refused (e.g.
    /// `-C:K-base-found`, `-C:K-base-open`, `-C:K-base-name`, `-C:K-using`,
    /// `-C:K`, `-F:templated`, `-F:using`, `-A:delta`).
    pub why: &'static str,
    /// A declaration responsible for the refusal.
    pub blame: DeclId,
}

impl std::fmt::Display for FriendRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "friend view refused ({}) at declaration {}", self.why, self.blame.index())
    }
}

impl std::error::Error for FriendRefusal {}

/// Counterfactual friend-binding view over a finished translation unit.
///
/// Owns one `ns_lookup::View`, sharing its indexes and memo tables across all
/// [`FriendView::binding`] queries on the same counterfactual.
pub struct FriendView<'a, 'c> {
    view: View<'a, 'c>,
}

impl std::fmt::Debug for FriendView<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FriendView").field("layout", &self.view.layout).finish_non_exhaustive()
    }
}

impl<'a, 'c> FriendView<'a, 'c> {
    /// Builds a friend-binding view over `ast` under counterfactual `cf`.
    ///
    /// # Errors
    /// Returns [`NsViewError`] if `cf` is structurally invalid (invalid decl
    /// or namespace IDs, parent cycles, invalid remove entries, etc.) or
    /// if the view lacks the source evidence required for a text edit.
    pub fn new(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Result<Self, NsViewError> {
        crate::ns_lookup::require_layout(ast)?;
        Ok(Self { view: View::new(ast, cf)? })
    }

    /// Answers what `friend` (a `Friend` declaration of the unit), with its
    /// declarator-id written `Q::name` when `as_if` is `Some`, binds under
    /// this view (spec/ast.md §23.8).
    ///
    /// # Errors
    /// Returns [`FriendRefusal`] when no stage 1a accept arm applies; callers
    /// should fall back to the exact path.
    pub fn binding(
        &self,
        friend: DeclId,
        as_if: Option<AsIf<'_>>,
    ) -> Result<FriendAnswer, FriendRefusal> {
        let ast = self.view.ast;
        step(1);
        if friend.index() == 0
            || friend.index() >= ast.decls.next_id().index()
            || ast.decls.get(friend).kind() != DeclKind::Friend
        {
            return Err(refuse(why::NOT_FRIEND, friend));
        }
        let form = ast.friend_form(friend);
        if matches!(form, FriendFormAnswer::NotCarried) {
            return Err(refuse(why::IMAGE, friend));
        }

        // Arm F0: frozen prefix before the edit front (any non-dependent,
        // non-introducing friend row with a bound entity, as written).
        if as_if.is_none()
            && !self.view.layout
            && let Some(ans) = self.try_frozen(friend, form)
        {
            tally(arm::F0);
            return Ok(ans);
        }

        let (fd, fd_kind, n_prime) = self.check_preconditions(friend, form)?;
        let written_qual = ast
            .decl_qualifier(fd)
            .or_else(|| form.row().and_then(crate::friend_form::FriendFormView::qualifier));

        if let Some(as_if) = as_if {
            if fd_kind != DeclKind::Function {
                return Err(refuse(why::TEMPLATE_CANDIDATE, fd));
            }
            return self.arm_qf(friend, fd, form, n_prime, Some(as_if), written_qual);
        }

        if let Some(nns) = written_qual {
            if fd_kind != DeclKind::Function {
                return Err(refuse(why::TEMPLATE_CANDIDATE, fd));
            }
            return self.arm_qf(friend, fd, form, n_prime, None, Some(nns));
        }

        match fd_kind {
            DeclKind::FunctionTemplate => self.arm_ut0(fd, n_prime),
            DeclKind::Function => self.arm_u(fd, n_prime),
            _ => Err(refuse(why::UNSUPPORTED_FORM, friend)),
        }
    }

    /// Checks all stage 1a preconditions (every arm except F0) and returns
    /// `(target_decl, target_kind, n_prime)`.
    fn check_preconditions(
        &self,
        friend: DeclId,
        form: FriendFormAnswer<'_>,
    ) -> Result<(DeclId, DeclKind, NsRef), FriendRefusal> {
        let ast = self.view.ast;
        if self.view.layout {
            return Err(refuse(why::LAYOUT, friend));
        }
        let Some(record) = ast.decls.lexical_ctx(friend) else {
            return Err(refuse(why::NOT_FRIEND, friend));
        };
        if self.view.in_templated(friend) {
            return Err(refuse(why::TEMPLATED, friend));
        }
        if is_local_class(ast, record) {
            return Err(refuse(why::LOCAL, friend));
        }
        if self.view.in_specialization(record) {
            return Err(refuse(why::TEMPLATED, friend));
        }

        let fd = match ast.decls.friend_target(friend) {
            FriendTarget::Decl(d) => d,
            FriendTarget::Type { .. } => return Err(refuse(why::TYPE_FRIEND, friend)),
        };
        let fd_kind = ast.decls.get(fd).kind();
        match fd_kind {
            DeclKind::Function | DeclKind::FunctionTemplate => {}
            DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => return Err(refuse(why::MEMBER_FRIEND, friend)),
            DeclKind::ClassTemplate
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization => {
                return Err(refuse(why::CLASS_FRIEND, friend));
            }
            _ => return Err(refuse(why::UNSUPPORTED_FORM, friend)),
        }
        if let Some(row) = form.row() {
            if row.has(FriendFormFlags::DEPENDENT) {
                return Err(refuse(why::TEMPLATED, friend));
            }
            if row.kind() == FriendFormKind::Specialization || row.args().is_some() {
                return Err(refuse(why::TEMPLATE_ID, friend));
            }
            if matches!(
                row.kind(),
                FriendFormKind::Constructor
                    | FriendFormKind::Destructor
                    | FriendFormKind::Conversion
            ) {
                return Err(refuse(why::MEMBER_FRIEND, friend));
            }
            if row.kind() == FriendFormKind::Class {
                return Err(refuse(why::CLASS_FRIEND, friend));
            }
        }
        if ast.spec_info(fd).is_some() {
            return Err(refuse(why::TEMPLATE_ID, friend));
        }
        if is_extern_c_fn(ast, fd) {
            return Err(refuse(why::LINKAGE, fd));
        }
        let Some(n_prime) = self.view.place_of(fd) else {
            return Err(refuse(why::REMOVED, fd));
        };
        let anchor = self.view.anchor(fd);
        if self.view.is_moved(fd) && self.view.partial_move(anchor, Friends::Detached) {
            return Err(refuse(why::PARTIAL_MOVE, anchor));
        }
        Ok((fd, fd_kind, n_prime))
    }

    /// Arm F0: frozen prefix before the edit front.
    fn try_frozen(&self, friend: DeclId, form: FriendFormAnswer<'_>) -> Option<FriendAnswer> {
        let ast = self.view.ast;
        let front = self.view.edit_front();
        if friend.index() >= front {
            return None;
        }
        let anchor = self.view.anchor(friend);
        if self.view.is_moved(friend) || self.view.in_remove(anchor) {
            return None;
        }
        if form.row().is_some_and(|v| v.has(FriendFormFlags::DEPENDENT)) {
            return None;
        }
        let fb = ast.friend_binding(friend);
        if fb.introduces {
            return None;
        }
        let bound = fb.bound?;
        let own_target = match ast.decls.friend_target(friend) {
            FriendTarget::Decl(d) => Some(d),
            FriendTarget::Type { .. } => None,
        };
        let (specialization, base) = match ast.spec_info(bound) {
            Some((_, spec)) => (true, ast.first(spec.template)),
            None => (false, ast.first(bound)),
        };
        // Pick a declaration strictly before the edit front (the latest
        // ordinary one, else the earliest other friend's, else `base`).
        let mut latest_ord: Option<DeclId> = None;
        let mut earliest_friend: Option<DeclId> = None;
        for r in ast.redecls_of(base) {
            step(1);
            if r.index() >= front || Some(r) == own_target {
                continue;
            }
            if is_friend_decl(ast, r) {
                earliest_friend = Some(earliest_friend.map_or(r, |cur| cur.min(r)));
            } else {
                latest_ord = Some(latest_ord.map_or(r, |cur| cur.max(r)));
            }
        }
        let entity = latest_ord.or(earliest_friend).unwrap_or(base);
        let ns = NsRef::Real(enclosing_namespace(ast, entity));
        Some(FriendAnswer::Bound {
            rule: fb.rule,
            entity,
            specialization,
            declared_before: BeforeFriend::Yes,
            ns,
        })
    }

    /// Arm UT∅: unqualified friend function template with no same-name
    /// `FunctionTemplate` standing in `n_prime` exactly (R1(b)).
    fn arm_ut0(&self, fd: DeclId, n_prime: NsRef) -> Result<FriendAnswer, FriendRefusal> {
        let ast = self.view.ast;
        let name = ast.decls.get(fd).name();
        if let Some(&c) = self.view.friends().unread.get(&n_prime) {
            return Err(refuse(why::UNREAD, c));
        }
        self.check_block_extern(n_prime, name)?;
        let idx = self.view.standing_index(n_prime, name, Friends::Detached);
        if let Some(u) = idx.first_using {
            return Err(refuse(why::USING, u));
        }
        if let Some(bad) = idx.non_fn_non_tag {
            return Err(refuse(why::NON_FUNCTION, bad));
        }
        if let Some(&t) = idx.templates.iter().chain(&idx.qual_templates).find(|&&r| r != fd) {
            return Err(refuse(why::TEMPLATE_CANDIDATE, t));
        }
        if let Some(qs) = self.view.friends().moved_qual_by_name.get(&name) {
            for &qfr in qs {
                step(1);
                if qfr != fd && ast.decls.get(qfr).kind() == DeclKind::FunctionTemplate {
                    return Err(refuse(why::TEMPLATE_CANDIDATE, qfr));
                }
            }
        }
        tally(arm::UT0);
        Ok(FriendAnswer::Introduces { rule: FriendBindingRule::InnermostNamespace, ns: n_prime })
    }

    /// Arm U: unqualified non-template function friend in exact scope `n_prime`.
    fn arm_u(&self, fd: DeclId, n_prime: NsRef) -> Result<FriendAnswer, FriendRefusal> {
        let ast = self.view.ast;
        let name = ast.decls.get(fd).name();
        if let Some(&c) = self.view.friends().unread.get(&n_prime) {
            return Err(refuse(why::UNREAD, c));
        }
        self.check_block_extern(n_prime, name)?;
        let idx = self.view.standing_index(n_prime, name, Friends::Detached);
        if let Some(u) = idx.first_using {
            return Err(refuse(why::USING, u));
        }
        if let Some(bad) = idx.non_fn_non_tag {
            return Err(refuse(why::NON_FUNCTION, bad));
        }
        let opts = StableOpts {
            friends: Friends::Detached,
            include_return: true,
            must_find: true,
            skip_span: None,
            force_recheck: false,
        };
        self.check_stable(fd, n_prime, opts)?;
        let Some(fd_key) = self.view.fn_key(fd) else {
            return Err(refuse(ns_rule::NOT_SIGNATURE, fd));
        };
        if let Some(&r) = idx.others.iter().find(|&&r| r != fd) {
            if is_extern_c_fn(ast, r) {
                return Err(refuse(why::LINKAGE, r));
            }
            return Err(refuse(why::CANDIDATE, r));
        }
        let mut matches: Vec<DeclId> = Vec::new();
        if let Some(bucket) = idx.by_key.get(&fd_key) {
            for &r in bucket {
                step(1);
                if r == fd {
                    continue;
                }
                self.check_same_return(fd, r)?;
                self.check_friend_default_arg_redecl(fd, r)?;
                matches.push(r);
            }
        }
        if matches.is_empty() {
            // A kept or moved qualified friend targeting `n_prime` under
            // `name` can redeclare the entity `fd` introduces (so `fd` is not
            // its entity's sole declaration). Refuse if one may match `fd`.
            if let Some(&qfr) = idx.qual_others.iter().find(|&&r| r != fd) {
                return Err(refuse(why::CANDIDATE, qfr));
            }
            if let Some(bucket) = idx.qual_by_key.get(&fd_key)
                && let Some(&qfr) = bucket.iter().find(|&&r| {
                    step(1);
                    r != fd
                })
            {
                return Err(refuse(why::CANDIDATE, qfr));
            }
            if let Some(qs) = self.view.friends().moved_qual_by_name.get(&name) {
                for &qfr in qs {
                    step(1);
                    if qfr == fd || ast.decls.get(qfr).kind() != DeclKind::Function {
                        continue;
                    }
                    if NsRef::Real(semantic_namespace(ast, qfr)) == n_prime
                        || !self.view.stable_function_with(qfr, Friends::Detached)
                    {
                        return Err(refuse(why::CANDIDATE, qfr));
                    }
                }
            }
            tally(arm::U_INTRODUCES);
            return Ok(FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: n_prime,
            });
        }
        let entity = pick_entity(ast, &matches);
        let declared_before = if !self.view.is_moved(fd)
            && matches.iter().any(|&r| {
                step(1);
                !self.view.is_moved(r) && r.index() < fd.index()
            }) {
            BeforeFriend::Yes
        } else {
            BeforeFriend::Depends
        };
        tally(arm::U_BOUND);
        Ok(FriendAnswer::Bound {
            rule: FriendBindingRule::InnermostNamespace,
            entity,
            specialization: false,
            declared_before,
            ns: n_prime,
        })
    }

    /// Arm QF: namespace-qualified non-template function friend, either as
    /// written (`as_if == None`) or under a hypothetical qualifier (`as_if`).
    #[allow(clippy::too_many_lines)]
    fn arm_qf(
        &self,
        friend: DeclId,
        fd: DeclId,
        form: FriendFormAnswer<'_>,
        n_prime: NsRef,
        as_if: Option<AsIf<'_>>,
        written_qual: Option<crate::ids::NnsId>,
    ) -> Result<FriendAnswer, FriendRefusal> {
        let ast = self.view.ast;
        let name = ast.decls.get(fd).name();

        let q_prime = match as_if {
            Some(spec) => self.resolve_as_if(friend, fd, n_prime, spec)?,
            None => self.resolve_written_qual(friend, written_qual)?,
        };

        // Namespaces pushed above the befriending class by Kiln's
        // `act_on_enter_declarator_scope(q_prime)` (`[dcl.meaning]`).
        let pushed = self.declarator_scope_chain(q_prime, n_prime);
        let qual_changed = as_if.is_some() && self.written_qual_ns(written_qual) != Some(q_prime);
        let force_recheck = qual_changed && (!pushed.is_empty() || written_qual.is_some());

        // When `as_if` replaces an existing written declarator-id qualifier,
        // skip the replaced qualifier's written-ref rows while still checking
        // the return type and all parameter types at `n_prime`.
        let skip_span = if as_if.is_some()
            && let Some(row) = form.row()
            && row.qualifier().is_some()
            && row.qualifier_loc().is_valid()
            && row.name_loc().is_valid()
        {
            Some(Span::new(row.qualifier_loc(), row.name_loc()))
        } else {
            None
        };

        let opts = StableOpts {
            friends: Friends::Detached,
            include_return: true,
            must_find: true,
            skip_span,
            force_recheck,
        };
        self.check_stable(fd, n_prime, opts)?;

        // Check every unqualified name after the declarator-id against the
        // pushed declarator-scope namespaces (and against `n_prime` when
        // `as_if` replaced a different written qualifier).
        let frozen_same_qual =
            !self.view.is_moved(fd) && !qual_changed && fd.index() < self.view.edit_front();
        let require_n_prime_chain = qual_changed && written_qual.is_some();
        if !frozen_same_qual && (!pushed.is_empty() || require_n_prime_chain) {
            self.view
                .check_declarator_scope(
                    fd,
                    skip_span,
                    n_prime,
                    &pushed,
                    require_n_prime_chain,
                    Friends::Detached,
                )
                .map_err(|blame| refuse(why::Q_NAME, blame))?;
        }

        let Some(fd_key) = self.view.fn_key(fd) else {
            return Err(refuse(ns_rule::NOT_SIGNATURE, fd));
        };

        // Search `q_prime` and its inline namespace set (P1: hidden included,
        // using-shadows excluded; P2: refuse if >=2 distinct namespaces match;
        // P4: refuse if any function template of the name stands there).
        let mut matched_ns: Option<NsRef> = None;
        let mut matches: Vec<DeclId> = Vec::new();
        for h in std::iter::once(q_prime).chain(self.view.inline_set(q_prime)) {
            step(1);
            if let Some(&c) = self.view.friends().unread.get(&h) {
                return Err(refuse(why::UNREAD, c));
            }
            self.check_block_extern(h, name)?;
            let idx = self.view.standing_index(h, name, Friends::Detached);
            if let Some(u) = idx.first_using {
                return Err(refuse(why::USING, u));
            }
            if let Some(&t) = idx.templates.iter().find(|&&r| r != fd) {
                return Err(refuse(why::TEMPLATE_CANDIDATE, t));
            }
            if let Some(&r) = idx.others.iter().find(|&&r| r != fd) {
                if is_extern_c_fn(ast, r) {
                    return Err(refuse(why::LINKAGE, r));
                }
                return Err(refuse(why::CANDIDATE, r));
            }
            if let Some(bucket) = idx.by_key.get(&fd_key) {
                for &r in bucket {
                    step(1);
                    if r == fd {
                        continue;
                    }
                    self.check_same_return(fd, r)?;
                    self.check_friend_default_arg_redecl(fd, r)?;
                    match matched_ns {
                        None => {
                            matched_ns = Some(h);
                            matches.push(r);
                        }
                        Some(prev) if prev == h => matches.push(r),
                        Some(_) => return Err(refuse(why::INLINE_AMBIGUOUS, r)),
                    }
                }
            }
        }

        let Some(holder_ns) = matched_ns else {
            tally(arm::QF_NOTFOUND);
            return Ok(FriendAnswer::NotFound);
        };

        let entity = pick_entity(ast, &matches);
        let fd_moved = self.view.is_moved(fd);
        let declared_before = if fd_moved {
            let front = self.view.edit_front();
            let in_frozen_prefix = matches.iter().any(|&r| {
                step(1);
                !self.view.is_moved(r) && r.index() < front
            });
            if in_frozen_prefix { BeforeFriend::Yes } else { BeforeFriend::Depends }
        } else {
            let any_kept_before = matches.iter().any(|&r| {
                step(1);
                !self.view.is_moved(r) && r.index() < fd.index()
            });
            if any_kept_before {
                BeforeFriend::Yes
            } else if matches.iter().all(|&r| {
                step(1);
                !self.view.is_moved(r)
            }) {
                // Every declaration of the entity is kept and declared after a
                // kept friend: never visible at the friend's point of lookup.
                tally(arm::QF_NOTFOUND);
                return Ok(FriendAnswer::NotFound);
            } else {
                BeforeFriend::Depends
            }
        };

        tally(arm::QF_BOUND);
        Ok(FriendAnswer::Bound {
            rule: FriendBindingRule::Qualified,
            entity,
            specialization: false,
            declared_before,
            ns: holder_ns,
        })
    }

    /// Namespaces pushed above the befriending class by Kiln's
    /// `act_on_enter_declarator_scope(q_prime)` (`push_scopes_between`):
    /// `q_prime` and its enclosing namespaces up to (excluding) the first
    /// namespace enclosing `n_prime`. Empty when `q_prime` is the global TU
    /// or encloses `n_prime`.
    fn declarator_scope_chain(&self, q_prime: NsRef, n_prime: NsRef) -> Vec<NsRef> {
        let tu = NsRef::Real(self.view.ast.tu);
        if q_prime == tu {
            return Vec::new();
        }
        let mut n_ancestors: HashSet<NsRef> = HashSet::new();
        let mut cur = Some(n_prime);
        for _ in 0..4096 {
            step(1);
            let Some(x) = cur else { break };
            n_ancestors.insert(x);
            cur = self.view.parent(x);
        }
        let mut pushed = Vec::new();
        let mut cur = Some(q_prime);
        for _ in 0..4096 {
            step(1);
            let Some(x) = cur else { break };
            if n_ancestors.contains(&x) {
                break;
            }
            pushed.push(x);
            cur = self.view.parent(x);
        }
        pushed
    }

    /// Pure lookup of an as-written namespace qualifier's primary namespace
    /// without recording a refusal tally.
    fn written_qual_ns(&self, written_qual: Option<crate::ids::NnsId>) -> Option<NsRef> {
        let ast = self.view.ast;
        let nns = written_qual?;
        if !self.view.namespace_nns(Some(nns)) {
            return None;
        }
        match ast.types.nns_view(nns) {
            Nns::Global => Some(NsRef::Real(ast.tu)),
            Nns::Namespace { ns, .. } => Some(NsRef::Real(self.view.ns_primary(ns))),
            Nns::NamespaceAlias { alias, .. } => {
                if self.view.is_moved(alias)
                    || !self.view.add_namespaces_of(alias).is_empty()
                    || self.view.alias_unsafe(alias)
                {
                    return None;
                }
                Some(NsRef::Real(self.view.ns_primary(alias)))
            }
            _ => None,
        }
    }

    /// Resolves an as-written namespace qualifier (§3.1). Class qualifiers
    /// are refused in stage 1a.
    fn resolve_written_qual(
        &self,
        friend: DeclId,
        written_qual: Option<crate::ids::NnsId>,
    ) -> Result<NsRef, FriendRefusal> {
        let ast = self.view.ast;
        let Some(nns) = written_qual else {
            return Err(refuse(why::QUALIFIER, friend));
        };
        if !self.view.namespace_nns(Some(nns)) {
            return Err(refuse(why::QUALIFIER, friend));
        }
        match ast.types.nns_view(nns) {
            Nns::Global => Ok(NsRef::Real(ast.tu)),
            Nns::Namespace { ns, .. } => Ok(NsRef::Real(self.view.ns_primary(ns))),
            Nns::NamespaceAlias { alias, .. } => {
                if self.view.is_moved(alias)
                    || !self.view.add_namespaces_of(alias).is_empty()
                    || self.view.alias_unsafe(alias)
                {
                    return Err(refuse(why::QUALIFIER, alias));
                }
                Ok(NsRef::Real(self.view.ns_primary(alias)))
            }
            _ => Err(refuse(why::QUALIFIER, friend)),
        }
    }

    /// Resolves a hypothetical `as_if` qualifier (§3.1).
    fn resolve_as_if(
        &self,
        friend: DeclId,
        fd: DeclId,
        n_prime: NsRef,
        spec: AsIf<'_>,
    ) -> Result<NsRef, FriendRefusal> {
        let ast = self.view.ast;
        let (mut cur, rest) = if spec.global {
            (NsRef::Real(ast.tu), spec.path)
        } else {
            let Some((&first, rest)) = spec.path.split_first() else {
                return Err(refuse(why::QUALIFIER, friend));
            };
            // Rule K′ holds on the classes around `fd` for the new unqualified
            // head (even if `fd` is before `edit_front`: the new head is looked
            // up in class scope and its bases first).
            let first_name = DeclName::ident(first);
            self.view
                .classes_around_k(fd, &[first_name], Friends::Detached)
                .map_err(|w| refuse(w, fd))?;
            // No class around `fd` may declare a member of that name or be
            // named `first` (injected-class-name).
            let mut cur_cls = ast.decls.lexical_ctx(fd);
            for _ in 0..4096 {
                step(1);
                let Some(c) = cur_cls else { break };
                match ast.decls.get(c).kind() {
                    DeclKind::Namespace | DeclKind::TranslationUnit => break,
                    DeclKind::CXXRecord => {
                        let def = ast.definition(c).unwrap_or(c);
                        if ast.decls.get(c).name() == first_name
                            || !ast.lookup.lookup_local(def, first_name).is_empty()
                        {
                            return Err(refuse(why::QUALIFIER, c));
                        }
                    }
                    _ => {}
                }
                cur_cls = ast.decls.lexical_ctx(c);
            }
            // Walk from `n_prime` out: the first component must be the sole
            // entity of its name on the chain, a namespace or safe kept alias.
            let mut target: Option<NsRef> = None;
            let mut chain_spaces: HashSet<NsRef> = HashSet::new();
            let mut scope = Some(n_prime);
            for _ in 0..4096 {
                step(1);
                let Some(x) = scope else { break };
                chain_spaces.insert(x);
                let Some(found) = self.view.scope_entities_with(x, first_name, Friends::Detached)
                else {
                    return Err(refuse(why::QUALIFIER, friend));
                };
                for &e in found.iter() {
                    if target.is_some_and(|t| t != e) {
                        return Err(refuse(why::QUALIFIER, friend));
                    }
                    target = Some(e);
                }
                scope = self.view.parent(x);
            }
            let Some(NsRef::Real(d)) = target else {
                return Err(refuse(why::QUALIFIER, friend));
            };
            // Refuse if `d` is only reached via a using-directive (whose
            // position relative to `fd` is not checked here): its non-inline
            // enclosing namespace must lie on `n_prime`'s chain.
            let owner = non_inline_enclosing_ns(&self.view, d);
            if !chain_spaces.contains(&owner) {
                return Err(refuse(why::QUALIFIER, d));
            }
            let resolved = self.check_qual_target(fd, d)?;
            (resolved, rest)
        };

        for &sym in rest {
            step(1);
            let r = self.view.lookup_with(
                cur,
                DeclName::ident(sym),
                &|item| self.view.nested_name_kind(item),
                None,
                false,
                Friends::Detached,
            );
            if self.view.take_fail().is_some() {
                return Err(refuse(why::QUALIFIER, friend));
            }
            let mut next: Option<NsRef> = None;
            for f in &r.found {
                // Only direct or inline-namespace holdings (directives and
                // using-declarations are position-sensitive).
                if !matches!(f.how, NsHow::Own | NsHow::Inline { .. }) {
                    return Err(refuse(why::QUALIFIER, friend));
                }
                let NsRef::Real(d) = f.decl else {
                    return Err(refuse(why::QUALIFIER, friend));
                };
                let n = self.check_qual_target(fd, d)?;
                if next.is_some_and(|m| m != n) {
                    return Err(refuse(why::QUALIFIER, d));
                }
                next = Some(n);
            }
            cur = next.ok_or_else(|| refuse(why::QUALIFIER, friend))?;
        }
        Ok(cur)
    }

    /// Validates that qualifier component `d` is a namespace or a safe,
    /// position-valid kept namespace alias, returning its primary namespace.
    fn check_qual_target(&self, fd: DeclId, d: DeclId) -> Result<NsRef, FriendRefusal> {
        let ast = self.view.ast;
        match ast.decls.get(d).kind() {
            DeclKind::Namespace => Ok(NsRef::Real(self.view.ns_primary(d))),
            DeclKind::NamespaceAlias => {
                // An added namespace alias has unknown position.
                if self.view.is_moved(d)
                    || !self.view.add_namespaces_of(d).is_empty()
                    || self.view.alias_unsafe(d)
                {
                    return Err(refuse(why::QUALIFIER, d));
                }
                let first = ast.first(d);
                if self.view.is_moved(fd) {
                    if first.index() >= self.view.edit_front() {
                        return Err(refuse(why::QUALIFIER, d));
                    }
                } else if first.index() >= fd.index() {
                    return Err(refuse(why::QUALIFIER, d));
                }
                Ok(NsRef::Real(self.view.ns_primary(d)))
            }
            _ => Err(refuse(why::QUALIFIER, d)),
        }
    }

    /// Runs `stable_result`, mapping `-no-table` to `-F:image`.
    fn check_stable(
        &self,
        fd: DeclId,
        place: NsRef,
        opts: StableOpts,
    ) -> Result<(), FriendRefusal> {
        self.view.stable_result(fd, place, opts).map_err(|w| {
            let mapped = if w == ns_rule::NO_TABLE { why::IMAGE } else { w };
            FriendRefusal { why: mapped, blame: fd }
        })
    }

    /// Refuses if `ns` has a kept or moved-in block-scope `extern` of `name`.
    fn check_block_extern(&self, ns: NsRef, name: DeclName) -> Result<(), FriendRefusal> {
        if let Some(xs) = self.view.local_externs().get(&(ns, name))
            && let Some(&x) = xs.iter().find(|&&x| {
                step(1);
                !self.view.in_remove(self.view.anchor(x))
            })
        {
            return Err(refuse(why::BLOCK_EXTERN, x));
        }
        if let Some(c) = self.view.moved_block_extern_in(ns, name) {
            return Err(refuse(why::BLOCK_EXTERN, c));
        }
        Ok(())
    }

    /// Refuses if `fd` and matching candidate `r` have different canonical
    /// return types.
    fn check_same_return(&self, fd: DeclId, r: DeclId) -> Result<(), FriendRefusal> {
        let ast = self.view.ast;
        let ret = |d: DeclId| {
            ast.decls
                .get(d)
                .ty()
                .and_then(|q| ast.types.proto(q))
                .map(|p| ast.types.canonical(p.ret))
        };
        match (ret(fd), ret(r)) {
            (Some(a), Some(b)) if a == b => Ok(()),
            _ => Err(refuse(why::RETURN_TYPE, r)),
        }
    }

    /// Refuses when `fd` and matching candidate `r` cannot legally redeclare
    /// each other under `[dcl.fct.default]/4` (WP-4770): a friend declaration
    /// specifying a default argument must be the only declaration of its
    /// function.
    fn check_friend_default_arg_redecl(&self, fd: DeclId, r: DeclId) -> Result<(), FriendRefusal> {
        let ast = self.view.ast;
        if ast.decls.function(fd).is_some_and(|f| fn_has_default_arg(ast, f)) {
            return Err(refuse(why::CANDIDATE, fd));
        }
        if is_friend_decl(ast, r)
            && ast.decls.function(r).is_some_and(|rf| fn_has_default_arg(ast, rf))
        {
            return Err(refuse(why::CANDIDATE, r));
        }
        Ok(())
    }
}

/// Records refusal rule `w` in the view tally and returns a [`FriendRefusal`].
fn refuse(w: &'static str, blame: DeclId) -> FriendRefusal {
    tally(w);
    FriendRefusal { why: w, blame }
}

/// Picks the representative declaration for a non-empty set of matching
/// declarations of the same entity: the latest ordinary declaration, else
/// the earliest other friend declaration.
fn pick_entity(ast: &Ast, matches: &[DeclId]) -> DeclId {
    let mut latest_ord: Option<DeclId> = None;
    let mut earliest_friend: Option<DeclId> = None;
    for &r in matches {
        step(1);
        if is_friend_decl(ast, r) {
            earliest_friend = Some(earliest_friend.map_or(r, |cur| cur.min(r)));
        } else {
            latest_ord = Some(latest_ord.map_or(r, |cur| cur.max(r)));
        }
    }
    latest_ord.or(earliest_friend).unwrap_or(matches[0])
}

/// True when `record` is a local class (lexically enclosed by a function).
fn is_local_class(ast: &Ast, record: DeclId) -> bool {
    let mut cur = ast.decls.lexical_ctx(record);
    for _ in 0..4096 {
        let Some(c) = cur else { return false };
        match ast.decls.get(c).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => return false,
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => return true,
            _ => cur = ast.decls.lexical_ctx(c),
        }
    }
    true
}

/// True when function or function-template `d` has C language linkage.
fn is_extern_c_fn(ast: &Ast, d: DeclId) -> bool {
    ast.is_extern_c(d)
        || ast.template_info(d).and_then(|i| i.pattern).is_some_and(|p| ast.is_extern_c(p))
}

/// The primary namespace (or TU) enclosing `d`, walking past classes and
/// transparent contexts.
fn enclosing_namespace(ast: &Ast, d: DeclId) -> DeclId {
    let mut cur = Some(d);
    for _ in 0..4096 {
        let Some(c) = cur else { return ast.tu };
        let k = ast.decls.get(c).kind();
        if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return ast.primary_context(c);
        }
        cur = ast.decls.get(c).ctx();
    }
    ast.tu
}

/// The innermost non-inline namespace enclosing declaration `d` in the view
/// (walking past inline namespaces).
fn non_inline_enclosing_ns(view: &View<'_, '_>, d: DeclId) -> NsRef {
    let mut cur = NsRef::Real(semantic_namespace(view.ast, d));
    for _ in 0..4096 {
        let is_inline = match cur {
            NsRef::Real(ns) => {
                view.ast.decls.namespace(ns).is_some_and(crate::decl::NamespaceData::is_inline)
            }
            NsRef::New(i) => view.cf.new_ns.get(i as usize).is_some_and(|n| n.inline),
        };
        if !is_inline {
            return cur;
        }
        match view.parent(cur) {
            Some(p) => cur = p,
            None => return cur,
        }
    }
    cur
}
