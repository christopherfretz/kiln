//! Cross-image substitution-key outcome subset and attempt views
//! (spec/ast.md §18.14.12, WP-5479).
//!
//! [`SubstKeyOutcome`] is the composed, self-contained outcome subset of one
//! committed substitution key: its cross-image identity, outcome, converted
//! and deduced arguments, substituted root slots, failure summary (with coarse
//! [`OutcomeFailReason`] and failed child by [`SubstKeyIdentity`]), recorded
//! rows (without candidate-list evidence routes on unresolved rows and with
//! selected winner routes only on resolved rows), and
//! [`DelegationRole::Produced`] delegations only.
//!
//! Every field is free of arena indices (`DeclId`, `ExprId`, `TypeId`,
//! `FileId`, `SubstKeyId`, raw `Loc` offsets) and recording-order indices, so
//! values from two independent AST / source-manager images compare directly
//! with `Eq`, `Ord`, and `Hash`.

use std::collections::VecDeque;

use kiln_diag::DiagId;
use kiln_source::{FileId, Loc, SourceManager};

use crate::decl::DeclKind;
use crate::diag_names::{DiagNames, SubstKeyNames};
use crate::ids::{ArgListId, DeclId};
use crate::types::{TypeFlags, TypeNames as _};

use super::{
    DelegationRole, FailReason, PlaceIncomplete, QualStep, REF_DEPENDENT_CALL, ROUTES_COMPLETE,
    RefLookup, RefRole, RootSlot, RootTag, Route, RouteKind, SPEC_BUILTIN, SUBST_DEPENDENT,
    SelectionPlace, SubstDelegation, SubstFail, SubstKeyId, SubstKind, SubstOutcome, SubstRef,
    SubstRefId, WrittenRefId, WrittenRefs, dump_names, dump_position,
};

/// A source position independent of `FileId` and raw `Loc` offsets
/// (spec/ast.md §18.14.12, WP-5479).
///
/// The main translation-unit file uses `file: None` so two independent parses
/// of the same unit under different main filenames compare equal; included
/// headers use their basename (`Some(basename)`). Unknown locations have
/// `file: None, line: 0, col: 0`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutcomePos {
    /// Basename of the file when not the main file (`None` for the main file
    /// or an unknown location).
    pub file: Option<String>,
    /// 1-based line number (`0` when unknown).
    pub line: u32,
    /// 1-based column number (`0` when unknown).
    pub col: u32,
}

/// Cross-image identity of a substitution key or delegation target
/// (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubstKeyIdentity {
    /// Substitution kind (`Alias`, `PartialMatch`, `DefaultArg`, `Deduction`, ...).
    pub kind: SubstKind,
    /// Canonical cross-image key header (e.g. `alias:Al@14:25<ns::X>`).
    pub header: String,
}

/// Cross-image identity of a declaration referenced in an outcome
/// (spec/ast.md §18.14.12, WP-5479).
///
/// Namespaces (and the global namespace `::`) carry `pos: None` and are
/// identified solely by their full canonical qualified name (without eliding
/// enclosing inline namespaces; unnamed namespaces spell `(anonymous
/// namespace)`). Non-namespace declarations carry their canonical qualified
/// name together with their declaration position.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutcomeDecl {
    /// Canonical qualified declaration name.
    pub name: String,
    /// Declaration source position (`None` for namespaces and the global
    /// namespace).
    pub pos: Option<OutcomePos>,
}

/// Coarse failure classification for cross-image `Eq` / `Ord` / `Hash` on
/// [`SubstKeyOutcome`] (spec/ast.md §18.14.12, WP-5479).
///
/// Failures of the same call that differ only in whether lookup found `0`
/// candidates or `>= 1` non-viable candidates collapse to
/// [`Self::NoViableCallee`]. The exact underlying diagnostic id remains
/// readable as evidence via [`SubstOutcomeContext::fail_diagnostic`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeFailReason {
    /// Partial-specialization or deduction mismatch ([`FailReason::MISMATCH`]).
    Mismatch,
    /// Associated constraint unsatisfied ([`FailReason::CONSTRAINT`]).
    Constraint,
    /// A delegated `Produced` child substitution failed ([`FailReason::CHILD`]).
    Child,
    /// Cached failure replayed without its original diagnostic ([`FailReason::MEMO`]).
    Memo,
    /// Call or call-operator lookup found no usable callee (0 candidates or
    /// `>= 1` non-viable candidates). Never used for an undeclared non-callee
    /// name.
    NoViableCallee,
    /// Any other diagnostic failure, identified by its stable diagnostic id.
    Diagnostic(&'static str),
}

/// Cross-image failure summary of a [`SubstOutcome::Failed`] key
/// (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutcomeFail {
    /// Coarse failure class used for outcome comparison.
    pub reason: OutcomeFailReason,
    /// Source position of the failing pattern entry, when recorded.
    pub entry: Option<OutcomePos>,
    /// The failed child delegation by cross-image identity (not a raw index
    /// into [`WrittenRefs::subst_delegations`]).
    pub child: Option<SubstKeyIdentity>,
}

/// Cross-image representation of one substituted root slot
/// (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeRootSlot {
    /// The root slot was not reached before substitution ended.
    NotReached,
    /// Substituting the root slot failed.
    Failed,
    /// Substituted template argument list (formatted without outer brackets,
    /// `<empty>` when empty).
    Args(String),
    /// Substituted type.
    Type(String),
    /// Substituted expression.
    Expr(String),
}

/// Cross-image resolution of a [`SubstRef`] row (spec/ast.md §18.14.12,
/// WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeResolution {
    /// Resolved to a concrete declaration.
    Entity(OutcomeDecl),
    /// Resolved to a built-in operator or candidate (`SPEC_BUILTIN`).
    Builtin,
    /// Remained dependent (`SUBST_DEPENDENT`).
    Dependent,
    /// Lookup or overload resolution did not produce a binding.
    Unresolved,
}

/// Cross-image lookup-path step in an [`OutcomeRoute`] (spec/ast.md
/// §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeRouteStep {
    /// Followed a using-directive at `pos` nominating namespace `target`.
    Udir {
        /// Nominated namespace (`pos: None`), when resolved.
        target: Option<OutcomeDecl>,
        /// Source position of the using-directive.
        pos: OutcomePos,
    },
    /// Entered inline namespace `ns` (`pos: None`).
    Inline(OutcomeDecl),
    /// Entered transparent anonymous record `record`.
    AnonRecord(OutcomeDecl),
}

/// Cross-image kind of a selected lookup [`OutcomeRoute`] (spec/ast.md
/// §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeRouteKind {
    /// Ordinary unqualified lookup from `scope`.
    Ordinary {
        /// Scope where lookup found the declaration.
        scope: OutcomeDecl,
        /// Using-directive path active for ordinary lookup.
        udir: Vec<OutcomeRouteStep>,
        /// Additional namespace/transparent steps (inline namespaces,
        /// anonymous records).
        steps: Vec<OutcomeRouteStep>,
    },
    /// Argument-dependent lookup in an associated namespace.
    AdlNamespace {
        /// Associated namespace (`pos: None`).
        ns: OutcomeDecl,
    },
    /// Argument-dependent lookup of a hidden friend in an associated class.
    AdlFriend {
        /// Associated class.
        class: OutcomeDecl,
    },
    /// Qualified namespace lookup.
    Qualified {
        /// Starting namespace (`pos: None`).
        ns: OutcomeDecl,
        /// Namespace steps traversed to the declaring namespace.
        steps: Vec<OutcomeRouteStep>,
    },
    /// Class member lookup.
    Member {
        /// Class searched.
        class: OutcomeDecl,
    },
}

/// One selected lookup route on a resolved [`OutcomeRow`] (spec/ast.md
/// §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutcomeRoute {
    /// How lookup reached `found`.
    pub kind: OutcomeRouteKind,
    /// Declaration found by this route.
    pub found: OutcomeDecl,
}

/// Route outcome of a resolved [`OutcomeRow`] (spec/ast.md §18.14.12,
/// WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeRoutes {
    /// Complete route set filtered to the row's selected winner route(s),
    /// sorted and deduplicated.
    Selected(Vec<OutcomeRoute>),
    /// Route set present but incomplete (fail-closed).
    Incomplete,
}

/// Cross-image representation of one recorded [`SubstRef`] row inside a
/// [`SubstKeyOutcome`] (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OutcomeRow {
    /// Start position of the pattern entry.
    pub entry_lo: OutcomePos,
    /// End position of the pattern entry.
    pub entry_hi: OutcomePos,
    /// Role of the pattern entry.
    pub role: RefRole,
    /// Resolution outcome (`Entity`, `Builtin`, `Dependent`, or `Unresolved`).
    pub resolution: OutcomeResolution,
    /// Declaration lookup found when distinct from `entity`.
    pub found: Option<OutcomeDecl>,
    /// Lookup-context (naming) class when recorded and distinct from
    /// `entity`'s semantic parent.
    pub naming_class: Option<OutcomeDecl>,
    /// The class of the object searched first without a result
    /// ([`SubstRef::missed_class`]).
    pub missed_class: Option<OutcomeDecl>,
    /// Source position of the definition-time using-directive, when any.
    pub udir: Option<OutcomePos>,
    /// How lookup found the name.
    pub how: RefLookup,
    /// Row flags (`REF_REWRITTEN`, `REF_REVERSED`, `SUBST_EXPANDED`,
    /// `SUBST_DEPENDENT`, `SPEC_BUILTIN`, `REF_UNRESOLVED`).
    pub flags: u8,
    /// Winner routes on resolved rows (`None` on `Unresolved` rows, where
    /// candidate routes are evidence, or when no route set is in scope).
    pub routes: Option<OutcomeRoutes>,
}

/// One recorded row handle in [`SubstKeyOutcomeHandles::rows`] (spec/ast.md
/// §18.14.12, WP-5479).
///
/// `row` is directly valid for [`WrittenRefs::subst_row`], and its underlying
/// [`SubstRef`] handles (`entry`, `entity`, `found`, `naming_class`,
/// `missed_class`, `udir`, `routes`) are valid for all existing `WrittenRefs` / `Ast` views.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutcomeRowRef {
    /// Handle into [`WrittenRefs::subst_row`].
    pub row: SubstRefId,
    /// `true` when the row's selected routes are part of the outcome (resolved,
    /// dependent, or builtin rows); `false` when the row is unresolved and its
    /// routes are candidate-list evidence only.
    pub routes_in_outcome: bool,
}

/// Handle-level failure summary of a [`SubstOutcome::Failed`] key
/// (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutcomeFailHandles {
    /// Coarse failure class (same classification as [`OutcomeFail::reason`]).
    pub reason: OutcomeFailReason,
    /// Failing pattern entry handle, when recorded.
    pub entry: Option<WrittenRefId>,
    /// Start location (`range.lo`) of [`Self::entry`], when recorded.
    pub entry_loc: Option<Loc>,
    /// Failed child delegation identity, when [`Self::reason`] is
    /// [`OutcomeFailReason::Child`].
    pub child: Option<SubstDelegation>,
    /// Committed [`SubstKeyId`] of [`Self::child`], when committed in this
    /// table.
    pub child_key: Option<SubstKeyId>,
    /// Exact underlying failure reason (evidence alongside [`Self::reason`]).
    pub diag: FailReason,
}

/// Handle-level outcome selection view of one committed substitution key
/// (spec/ast.md §18.14.12, WP-5479).
///
/// Reuses the existing raw handles (`SubstKeyId`, `DeclId`, `Loc`,
/// `ArgListId`, `SubstRefId`, `SubstDelegation`) verbatim without formatting
/// or stringifying; every handle is directly valid for the existing
/// `WrittenRefs`, `Ast`, `TypeContext`, and `SourceManager` views.
///
/// For the pre-formatted Display / single-image `Eq + Ord + Hash` form, see
/// [`SubstKeyOutcome`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubstKeyOutcomeHandles {
    /// Handle of this committed substitution key.
    pub key: SubstKeyId,
    /// Substitution kind.
    pub kind: SubstKind,
    /// Canonical first declaration of the template or pattern.
    pub template: DeclId,
    /// The specialization entity produced or defined by this key (`Some(decl)`,
    /// matching the selecting row's `entity`, for specialization-producing
    /// kinds when `outcome == SubstOutcome::Substituted`: selected
    /// `PartialMatch`, `BaseClause`, `VarInit`, `ConstexprBody`), or `None`
    /// when the key failed, was an unselected partial, or produces no entity.
    pub specialization: Option<DeclId>,
    /// Outcome status (`Substituted`, `Unsatisfied`, `Failed`, `Rejected`).
    pub outcome: SubstOutcome,
    /// Canonical converted argument list (`TypeContext::args`).
    pub converted_args: ArgListId,
    /// Canonical deduced argument list (`TypeContext::args`), when present
    /// (`PartialMatch`).
    pub deduced_args: Option<ArgListId>,
    /// Handle-level failure summary, present iff `outcome == SubstOutcome::Failed`.
    pub fail: Option<OutcomeFailHandles>,
    /// Outcome rows ordered by spelling `(FileId, byte_offset)` of
    /// `wr.get(sr.entry).range.lo` (`None` before `Some`, `None` only for
    /// [`Loc::INVALID`]), breaking ties by recorded push order within
    /// `wr.subst_rows(key)`.
    pub rows: Vec<OutcomeRowRef>,
    /// [`DelegationRole::Produced`] delegations of `key`, in recorded order.
    pub produced_delegations: Vec<SubstDelegation>,
}

impl SubstKeyOutcomeHandles {
    /// Substituted root slots of this key (`wr.subst_root(self.key)`).
    #[inline]
    #[must_use]
    pub fn root<'a>(&self, wr: &'a WrittenRefs) -> &'a [RootSlot] {
        wr.subst_root(self.key)
    }
}

/// Composed, cross-image outcome subset of one committed substitution key
/// (spec/ast.md §18.14.12, WP-5479).
///
/// This is the pre-formatted Display / single-image `Eq + Ord + Hash` form.
/// Excludes evidence (`DelegationRole::Attempt` delegations, unresolved-row
/// candidate routes, `spec_search` found sets, selection places, and exact
/// diagnostic spelling on `NoViableCallee`). For raw AST handles without
/// formatting, see [`SubstKeyOutcomeHandles`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubstKeyOutcome {
    /// Cross-image identity of this key.
    pub identity: SubstKeyIdentity,
    /// Key outcome (`Substituted`, `Unsatisfied`, `Failed`, `Rejected`).
    pub outcome: SubstOutcome,
    /// Canonical converted template arguments.
    pub converted_args: String,
    /// Canonical deduced template arguments, when recorded.
    pub deduced_args: Option<String>,
    /// Substituted root slots in slot order.
    pub root: Vec<OutcomeRootSlot>,
    /// Failure summary for a `Failed` key.
    pub fail: Option<OutcomeFail>,
    /// Recorded substitution rows, sorted and deduplicated.
    pub rows: Vec<OutcomeRow>,
    /// `DelegationRole::Produced` delegations only, sorted and deduplicated.
    pub produced_delegations: Vec<SubstKeyIdentity>,
}

/// Three-valued recursive outcome membership of a committed substitution key
/// (spec/ast.md §18.14.12, WP-5479).
///
/// Computed as the three-valued least fixed point over
/// [`DelegationRole::Produced`] attachments (`InOutcome > Unplaced >
/// EvidenceOnly`):
/// - [`Self::InOutcome`]: reachable via `Produced` attachments from at least
///   one non-[`SelectionPlace::Subst`] `Produced` place attachment.
/// - [`Self::Unplaced`]: not `InOutcome`, and either carries its own
///   [`PlaceIncomplete`] mark (regardless of existing attachments), fails
///   closed with zero owners, or is reachable via `Produced` attachments from
///   an `Unplaced` seed. When reached only by propagation, carries the minimum
///   `PlaceIncomplete` discriminant among all reaching `Unplaced` seeds.
/// - [`Self::EvidenceOnly`]: everything else (attempt-only attachments without
///   `PlaceIncomplete`, keys reachable only through `Attempt` edges/holders,
///   and unreachable cycles without `PlaceIncomplete`).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyOutcomeMembership {
    /// Reachable from a non-`Subst` `Produced` place attachment via `Produced`
    /// edges.
    InOutcome,
    /// Not part of the unit's outcome (attempt-only without `PlaceIncomplete`,
    /// reachable only through `Attempt` edges/holders, or an unreachable cycle).
    EvidenceOnly,
    /// Placement is incomplete (on this key itself or on an ancestor reaching
    /// it via `Produced` edges); whether the key belongs to the outcome is
    /// unknown, so a consumer comparing two images treats it as part of the
    /// outcome rather than discarding it as evidence.
    Unplaced(PlaceIncomplete),
}

/// One direct owner (attachment holder) of a committed substitution key
/// (spec/ast.md §18.14.12, WP-5479).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubstKeyOwner {
    /// Another committed substitution key that delegates to this key.
    Key(SubstKeyId),
    /// A selection place linked to this key.
    Place(SelectionPlace),
}

/// On-demand O(V + E) index of every committed substitution key's owners,
/// local attachment role, and recursive [`KeyOutcomeMembership`]
/// (spec/ast.md §18.14.12, WP-5479).
///
/// Built from [`WrittenRefs::subst_outcome_index`] without adding persisted
/// reverse tables.
#[derive(Clone, Debug)]
pub struct SubstOutcomeIndex {
    owners_pool: Vec<(SubstKeyOwner, DelegationRole)>,
    owners_spans: Vec<(u32, u32)>,
    roles: Vec<DelegationRole>,
    membership: Vec<KeyOutcomeMembership>,
}

impl SubstOutcomeIndex {
    /// Builds the owner, role, and recursive outcome-membership index for all
    /// committed substitution keys in `wr`.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "three-valued least-fixed-point BFS (InOutcome > Unplaced > EvidenceOnly)"
    )]
    pub fn build(wr: &WrittenRefs) -> Self {
        let n = wr.subst_key_len();
        if n == 0 {
            return Self {
                owners_pool: Vec::new(),
                owners_spans: Vec::new(),
                roles: Vec::new(),
                membership: Vec::new(),
            };
        }

        let mut raw_owners: Vec<Vec<(SubstKeyOwner, DelegationRole)>> = vec![Vec::new(); n];
        let mut prod_out: Vec<Vec<SubstKeyId>> = vec![Vec::new(); n];
        let mut in_outcome = vec![false; n];
        let mut queue = VecDeque::new();

        for i in 0..n {
            let id = SubstKeyId::from_index(i);
            for (d, role) in wr.subst_delegations_with_roles(id) {
                let Some(child) = wr.subst_delegation_key(d) else { continue };
                if child == id || child.index() >= n {
                    continue;
                }
                raw_owners[child.index()].push((SubstKeyOwner::Key(id), role));
                if role == DelegationRole::Produced {
                    prod_out[i].push(child);
                }
            }
            for (place, role) in wr.subst_attempt_places_with_roles(id) {
                raw_owners[i].push((SubstKeyOwner::Place(place), role));
                if role == DelegationRole::Produced {
                    match place {
                        SelectionPlace::Subst(parent) => {
                            if parent != id && parent.index() < n {
                                prod_out[parent.index()].push(id);
                            }
                        }
                        SelectionPlace::Written(_)
                        | SelectionPlace::Spec(_)
                        | SelectionPlace::TokenLess(_)
                        | SelectionPlace::SpecEntry { .. } => {
                            if !in_outcome[i] {
                                in_outcome[i] = true;
                                queue.push_back(id);
                            }
                        }
                    }
                }
            }
        }

        while let Some(holder) = queue.pop_front() {
            for &child in &prod_out[holder.index()] {
                if !in_outcome[child.index()] {
                    in_outcome[child.index()] = true;
                    queue.push_back(child);
                }
            }
        }

        // Second pass (Unknown / Unplaced least fixed point, O(V + E)):
        // Bucket non-InOutcome Unknown seeds by PlaceIncomplete discriminant
        // and drain each bucket in ascending discriminant order so every
        // reached non-InOutcome key receives the minimum reaching
        // PlaceIncomplete discriminant without revisiting any edge.
        let mut unknown_buckets: [Vec<SubstKeyId>; PlaceIncomplete::ALL.len()] =
            std::array::from_fn(|_| Vec::new());
        for (i, list) in raw_owners.iter().enumerate() {
            if in_outcome[i] {
                continue;
            }
            let id = SubstKeyId::from_index(i);
            let seed_pi = wr
                .subst_place_incomplete(id)
                .or_else(|| list.is_empty().then_some(PlaceIncomplete::Unplaced));
            if let Some(pi) = seed_pi {
                unknown_buckets[pi as usize].push(id);
            }
        }
        let mut reached_unknown: Vec<Option<PlaceIncomplete>> = vec![None; n];
        for (disc, seeds) in unknown_buckets.into_iter().enumerate() {
            if seeds.is_empty() {
                continue;
            }
            let pi = PlaceIncomplete::ALL[disc];
            for seed in seeds {
                if reached_unknown[seed.index()].is_none() {
                    reached_unknown[seed.index()] = Some(pi);
                    queue.push_back(seed);
                }
            }
            while let Some(holder) = queue.pop_front() {
                for &child in &prod_out[holder.index()] {
                    if !in_outcome[child.index()] && reached_unknown[child.index()].is_none() {
                        reached_unknown[child.index()] = Some(pi);
                        queue.push_back(child);
                    }
                }
            }
        }

        let mut owners_pool = Vec::new();
        let mut owners_spans = Vec::with_capacity(n);
        let mut roles = Vec::with_capacity(n);
        let mut membership = Vec::with_capacity(n);

        for (i, mut list) in raw_owners.into_iter().enumerate() {
            list.sort_unstable_by_key(|&(owner, _)| owner);
            let mut deduped: Vec<(SubstKeyOwner, DelegationRole)> = Vec::with_capacity(list.len());
            for (owner, role) in list {
                if let Some(last) = deduped.last_mut()
                    && last.0 == owner
                {
                    last.1 = last.1.join(role);
                } else {
                    deduped.push((owner, role));
                }
            }
            let lo = u32::try_from(owners_pool.len()).unwrap_or(u32::MAX);
            let len = u32::try_from(deduped.len()).unwrap_or(u32::MAX);
            let role = if deduped.iter().any(|&(_, r)| r == DelegationRole::Produced) {
                DelegationRole::Produced
            } else {
                DelegationRole::Attempt
            };
            let id = SubstKeyId::from_index(i);
            let mem = if in_outcome[i] {
                KeyOutcomeMembership::InOutcome
            } else if let Some(pi) = wr.subst_place_incomplete(id).or(reached_unknown[i]) {
                KeyOutcomeMembership::Unplaced(pi)
            } else {
                KeyOutcomeMembership::EvidenceOnly
            };
            owners_pool.extend(deduped);
            owners_spans.push((lo, len));
            roles.push(role);
            membership.push(mem);
        }

        Self { owners_pool, owners_spans, roles, membership }
    }

    /// Direct owners (delegating keys and linked selection places) of `id`,
    /// sorted by [`SubstKeyOwner`], each paired with its [`DelegationRole`].
    #[must_use]
    pub fn key_owners(&self, id: SubstKeyId) -> &[(SubstKeyOwner, DelegationRole)] {
        let Some(&(lo, len)) = self.owners_spans.get(id.index()) else { return &[] };
        let lo = lo as usize;
        &self.owners_pool[lo..lo + len as usize]
    }

    /// Local attachment role of `id`: [`DelegationRole::Produced`] if any
    /// direct owner attaches `id` as `Produced`, else
    /// [`DelegationRole::Attempt`].
    #[must_use]
    pub fn key_role(&self, id: SubstKeyId) -> DelegationRole {
        self.roles.get(id.index()).copied().unwrap_or(DelegationRole::Attempt)
    }

    /// Three-valued recursive outcome membership of `id`
    /// (spec/ast.md §18.14.12).
    #[must_use]
    pub fn key_membership(&self, id: SubstKeyId) -> KeyOutcomeMembership {
        self.membership.get(id.index()).copied().unwrap_or(KeyOutcomeMembership::EvidenceOnly)
    }

    /// Returns `true` ONLY when `self.key_membership(id)` is
    /// [`KeyOutcomeMembership::InOutcome`].
    ///
    /// Note: [`KeyOutcomeMembership::Unplaced`] returns `false` here because
    /// membership is **unknown**, NOT because the key is known to be evidence
    /// only. Consumers that must keep unplaced keys as outcome should match on
    /// [`Self::key_membership`] directly.
    #[must_use]
    pub fn key_in_outcome(&self, id: SubstKeyId) -> bool {
        self.key_membership(id) == KeyOutcomeMembership::InOutcome
    }
}

/// Cached per-unit projector for building cross-image [`SubstKeyOutcome`]s
/// and attempt views (spec/ast.md §18.14.12, WP-5479).
///
/// Construct once per unit with [`WrittenRefs::subst_outcome_context`] when
/// inspecting many keys; for a single key, [`WrittenRefs::subst_key_outcome`]
/// avoids precomputing headers for the rest of the unit.
pub struct SubstOutcomeContext<'a> {
    ast: &'a crate::Ast,
    sm: &'a SourceManager,
    main: Option<FileId>,
    subst_names: Option<SubstKeyNames>,
    key_headers: Vec<String>,
    index: SubstOutcomeIndex,
}

impl std::fmt::Debug for SubstOutcomeContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubstOutcomeContext")
            .field("main", &self.main)
            .field("keys", &self.key_headers.len())
            .finish()
    }
}

impl<'a> SubstOutcomeContext<'a> {
    /// Builds a context over `ast`'s committed substitution keys.
    #[must_use]
    pub fn new(ast: &'a crate::Ast, sm: &'a SourceManager, main: Option<FileId>) -> Self {
        let refs = &ast.written_refs;
        let subst_names = (refs.subst_key_len() != 0).then(|| SubstKeyNames::new(ast, main));
        let names = dump_names(ast, sm);
        let canon = names.canonical_args().with_subst_names(subst_names.as_ref());
        let pos = |loc: Loc| {
            let (f, lc) = dump_position(sm, main, loc);
            f + &lc
        };
        let key_headers = refs.subst_headers(ast, &canon, &pos);
        let index = refs.subst_outcome_index();
        Self { ast, sm, main, subst_names, key_headers, index }
    }

    /// Borrowed reference to the precomputed [`SubstOutcomeIndex`].
    #[must_use]
    pub fn index(&self) -> &SubstOutcomeIndex {
        &self.index
    }

    /// Direct owners (delegating keys and linked selection places) of `id`,
    /// sorted by [`SubstKeyOwner`], each paired with its [`DelegationRole`].
    #[must_use]
    pub fn key_owners(&self, id: SubstKeyId) -> &[(SubstKeyOwner, DelegationRole)] {
        self.index.key_owners(id)
    }

    /// Local attachment role of `id` (`Produced` if any direct owner attaches
    /// `id` as `Produced`, else `Attempt`).
    #[must_use]
    pub fn key_role(&self, id: SubstKeyId) -> DelegationRole {
        self.index.key_role(id)
    }

    /// Three-valued recursive outcome membership of `id`
    /// (spec/ast.md §18.14.12).
    #[must_use]
    pub fn key_membership(&self, id: SubstKeyId) -> KeyOutcomeMembership {
        self.index.key_membership(id)
    }

    /// Returns `true` ONLY when `self.key_membership(id)` is
    /// [`KeyOutcomeMembership::InOutcome`].
    ///
    /// Note: [`KeyOutcomeMembership::Unplaced`] returns `false` here because
    /// membership is **unknown**, NOT because the key is known to be evidence
    /// only. Consumers that must keep unplaced keys as outcome should match on
    /// [`Self::key_membership`] directly.
    #[must_use]
    pub fn key_in_outcome(&self, id: SubstKeyId) -> bool {
        self.index.key_in_outcome(id)
    }

    fn written_names(&self) -> DiagNames<'_> {
        dump_names(self.ast, self.sm)
    }

    fn canon_names(&self) -> DiagNames<'_> {
        self.written_names().canonical_args().with_subst_names(self.subst_names.as_ref())
    }

    fn pos_string(&self, loc: Loc) -> String {
        let (f, lc) = dump_position(self.sm, self.main, loc);
        f + &lc
    }

    /// Cross-image identity of committed key `id`.
    #[must_use]
    pub fn key_identity(&self, id: SubstKeyId) -> SubstKeyIdentity {
        let k = self.ast.written_refs.subst_key(id);
        SubstKeyIdentity { kind: k.kind, header: self.key_headers[id.index()].clone() }
    }

    /// Cross-image identity of delegation `d`.
    #[must_use]
    pub fn delegation_identity(&self, d: SubstDelegation) -> SubstKeyIdentity {
        if let Some(other) = self.ast.written_refs.subst_delegation_key(d) {
            return self.key_identity(other);
        }
        let canon = self.canon_names();
        let pos = |loc: Loc| self.pos_string(loc);
        let mut header = String::new();
        WrittenRefs::write_key_identity(
            (d.kind, d.template, d.args, d.extra),
            self.ast,
            &canon,
            &pos,
            &mut header,
        );
        SubstKeyIdentity { kind: d.kind, header }
    }

    /// Evidence: the exact diagnostic id recorded on `Failed` key `id`, if it
    /// failed with a diagnostic (`None` for non-failed keys or non-diagnostic
    /// reasons such as `Mismatch`, `Constraint`, `Child`, `Memo`).
    #[must_use]
    pub fn fail_diagnostic(&self, id: SubstKeyId) -> Option<&'static str> {
        let f = self.ast.written_refs.subst_fail(id)?;
        f.reason.diag().map(DiagId::name)
    }

    /// Handle-level outcome selection view of committed key `id`
    /// (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn key_outcome_handles(&self, id: SubstKeyId) -> SubstKeyOutcomeHandles {
        self.ast.written_refs.subst_key_outcome_handles(id, self.ast, self.sm)
    }

    /// Cross-image [`SubstKeyOutcome`] of committed key `id`.
    #[must_use]
    pub fn key_outcome(&self, id: SubstKeyId) -> SubstKeyOutcome {
        let canon = self.canon_names();
        let written = self.written_names();
        build_key_outcome(
            self.ast,
            self.sm,
            self.main,
            id,
            &canon,
            &written,
            |k| self.key_identity(k),
            |d| self.delegation_identity(d),
        )
    }

    /// Attempts view for key `id`: sorted, deduplicated cross-image identities
    /// of its [`DelegationRole::Attempt`](super::DelegationRole::Attempt)
    /// delegations.
    ///
    /// Evidence: not guaranteed equal across memo or instantiation order
    /// (spec/ast.md §18.14.12).
    #[must_use]
    pub fn key_attempts(&self, id: SubstKeyId) -> Vec<SubstKeyIdentity> {
        let mut out: Vec<SubstKeyIdentity> = self
            .ast
            .written_refs
            .subst_key_attempts(id)
            .map(|d| self.delegation_identity(d))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Attempts view for selection place `place`: sorted, deduplicated
    /// cross-image identities of the attempt keys recorded at `place`.
    ///
    /// Evidence: not guaranteed equal across memo or instantiation order
    /// (spec/ast.md §18.14.12).
    #[must_use]
    pub fn place_attempts(&self, place: SelectionPlace) -> Vec<SubstKeyIdentity> {
        let mut out: Vec<SubstKeyIdentity> = self
            .ast
            .written_refs
            .subst_attempts_at(place)
            .iter()
            .map(|&k| self.key_identity(k))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Cross-image declaration projection using this context's canonical
    /// naming policy (`pos: None` for namespaces).
    #[must_use]
    pub fn outcome_decl(&self, d: DeclId) -> OutcomeDecl {
        let canon = self.canon_names();
        outcome_decl(self.ast, self.sm, self.main, &canon, d)
    }
}

impl WrittenRefs {
    /// Builds an on-demand [`SubstOutcomeIndex`] computing every committed
    /// key's owners, local role, and recursive [`KeyOutcomeMembership`]
    /// (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_outcome_index(&self) -> SubstOutcomeIndex {
        SubstOutcomeIndex::build(self)
    }

    /// Handle-level outcome selection view of committed key `id` reusing raw
    /// AST/source handles verbatim (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_key_outcome_handles(
        &self,
        id: SubstKeyId,
        ast: &crate::Ast,
        sm: &SourceManager,
    ) -> SubstKeyOutcomeHandles {
        debug_assert!(std::ptr::eq(self, &raw const ast.written_refs));
        build_key_outcome_handles(ast, sm, id)
    }

    /// Builds a [`SubstOutcomeContext`] for projecting this table's committed
    /// substitution keys to cross-image [`SubstKeyOutcome`]s and attempt views
    /// (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_outcome_context<'a>(
        &'a self,
        ast: &'a crate::Ast,
        sm: &'a SourceManager,
        main: Option<FileId>,
    ) -> SubstOutcomeContext<'a> {
        debug_assert!(std::ptr::eq(self, &raw const ast.written_refs));
        SubstOutcomeContext::new(ast, sm, main)
    }

    /// Projects one committed substitution key `id` to its cross-image
    /// [`SubstKeyOutcome`] without precomputing headers for other keys
    /// (spec/ast.md §18.14.12, WP-5479).
    #[must_use]
    pub fn subst_key_outcome(
        &self,
        id: SubstKeyId,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
    ) -> SubstKeyOutcome {
        debug_assert!(std::ptr::eq(self, &raw const ast.written_refs));
        let subst_names = (self.subst_key_len() != 0).then(|| SubstKeyNames::new(ast, main));
        let written = dump_names(ast, sm);
        let canon = written.canonical_args().with_subst_names(subst_names.as_ref());
        let pos = |loc: Loc| {
            let (f, lc) = dump_position(sm, main, loc);
            f + &lc
        };
        let key_id = |k_id: SubstKeyId| {
            let k = self.subst_key(k_id);
            let mut header = String::new();
            Self::write_key_identity(
                (k.kind, k.template, k.args, k.extra),
                ast,
                &canon,
                &pos,
                &mut header,
            );
            SubstKeyIdentity { kind: k.kind, header }
        };
        let deleg_id = |d: SubstDelegation| {
            let mut header = String::new();
            Self::write_key_identity(
                (d.kind, d.template, d.args, d.extra),
                ast,
                &canon,
                &pos,
                &mut header,
            );
            SubstKeyIdentity { kind: d.kind, header }
        };
        build_key_outcome(ast, sm, main, id, &canon, &written, key_id, deleg_id)
    }

    /// Attempts attached to key `id`: its
    /// [`DelegationRole::Attempt`](super::DelegationRole::Attempt) delegations
    /// (spec/ast.md §18.14.12, WP-5479).
    ///
    /// Counterpart to [`Self::subst_attempts_at`] (attempts attached to a
    /// [`SelectionPlace`]).
    pub fn subst_key_attempts(&self, id: SubstKeyId) -> impl Iterator<Item = SubstDelegation> + '_ {
        self.subst_attempt_delegations(id)
    }
}

fn build_key_outcome_handles(
    ast: &crate::Ast,
    sm: &SourceManager,
    id: SubstKeyId,
) -> SubstKeyOutcomeHandles {
    let refs = &ast.written_refs;
    let k = refs.subst_key(id);
    let specialization = key_specialization(ast, k);

    let fail = refs.subst_fail(id).map(|f| OutcomeFailHandles {
        reason: classify_fail_reason(refs, id, f),
        entry: f.entry,
        entry_loc: f.entry.map(|e| refs.get(e).range.lo),
        child: refs.subst_fail_child(id),
        child_key: refs.subst_fail_child_key(id),
        diag: f.reason,
    });

    let mut rows: Vec<OutcomeRowRef> = refs
        .subst_row_ids(id)
        .map(|row| {
            let sr = refs.subst_row(row);
            let routes_in_outcome =
                sr.entity.is_some() || sr.flags & (SUBST_DEPENDENT | SPEC_BUILTIN) != 0;
            OutcomeRowRef { row, routes_in_outcome }
        })
        .collect();
    // Deterministic within one image: spelling (FileId, byte_offset) with
    // None (Loc::INVALID) before Some; stable sort preserves recorded push
    // order for ties at the same spelling offset.
    rows.sort_by_key(|r| {
        let lo = refs.get(refs.subst_row(r.row).entry).range.lo;
        sm.file_and_offset(sm.spelling_loc(lo))
    });

    let produced_delegations: Vec<SubstDelegation> = refs.subst_produced_delegations(id).collect();

    SubstKeyOutcomeHandles {
        key: id,
        kind: k.kind,
        template: k.template,
        specialization,
        outcome: k.outcome,
        converted_args: k.args,
        deduced_args: k.deduced(),
        fail,
        rows,
        produced_delegations,
    }
}

/// Resolves the specialization declaration produced or defined by `k` from
/// `ast`'s template tables without extra storage (spec/ast.md §18.14.12).
fn key_specialization(ast: &crate::Ast, k: &super::SubstKey) -> Option<DeclId> {
    if k.outcome != SubstOutcome::Substituted {
        return None;
    }
    match k.kind {
        SubstKind::PartialMatch => {
            let primary = ast
                .partial_spec_info(k.template)
                .map_or(k.template, |(_, p)| ast.first(p.template));
            let spec = ast.templates.find_spec(primary, k.args)?;
            let (_, info) = ast.spec_info(spec)?;
            info.from_args?;
            let sel = ast.first(info.from);
            let matches_selected = k.template == sel
                || ast
                    .templates
                    .instantiated_from_map(k.template)
                    .is_some_and(|pat| ast.first(pat) == sel);
            matches_selected.then(|| ast.first(spec))
        }
        SubstKind::BaseClause | SubstKind::VarInit | SubstKind::ConstexprBody => {
            if let Some(spec) = ast.templates.find_spec(k.template, k.args) {
                return Some(ast.first(spec));
            }
            let parent = ast.decls.get(k.template).ctx()?;
            let parent_tmpl = ast.described_template(parent)?;
            let parent_spec = ast.templates.find_spec(ast.first(parent_tmpl), k.args)?;
            let member = ast.templates.find_member(parent_spec, k.template)?;
            Some(ast.first(member))
        }
        SubstKind::Alias
        | SubstKind::DefaultArg
        | SubstKind::NttpType
        | SubstKind::Satisfaction
        | SubstKind::Deduction => None,
    }
}

#[allow(clippy::too_many_arguments, reason = "shared single-key and context outcome builder")]
fn build_key_outcome(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    id: SubstKeyId,
    canon: &DiagNames<'_>,
    written: &DiagNames<'_>,
    key_id: impl Fn(SubstKeyId) -> SubstKeyIdentity,
    deleg_id: impl Fn(SubstDelegation) -> SubstKeyIdentity,
) -> SubstKeyOutcome {
    let refs = &ast.written_refs;
    let k = refs.subst_key(id);
    let identity = key_id(id);

    let shown = match k.kind {
        SubstKind::PartialMatch => {
            ast.partial_spec_info(k.template).map_or(k.template, |(_, p)| p.template)
        }
        _ => k.template,
    };
    let arg_names = canon.for_key_arguments();
    let mut converted_args = String::new();
    crate::types::write_arg_list_scoped_of(
        &ast.types,
        &arg_names,
        shown,
        k.args,
        &mut converted_args,
    );
    let deduced_args = k.deduced().map(|list| {
        let mut s = String::new();
        crate::types::write_arg_list_scoped_of(&ast.types, &arg_names, k.template, list, &mut s);
        s
    });

    let dependent_args = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
    let dependent_alias_names = written.for_dependent_alias_root();
    let root_names = if matches!(k.kind, SubstKind::Alias | SubstKind::NttpType)
        && ast.types.arg_list_flags(k.args).intersects(dependent_args)
    {
        &dependent_alias_names
    } else {
        written
    };
    let root: Vec<OutcomeRootSlot> =
        refs.subst_root(id).iter().map(|slot| project_root_slot(slot, ast, root_names)).collect();

    let fail = refs.subst_fail(id).map(|f| project_fail(refs, sm, main, id, f, &deleg_id));

    let mut rows: Vec<OutcomeRow> =
        refs.subst_rows(id).iter().map(|sr| project_row(ast, sm, main, canon, sr)).collect();
    rows.sort();
    rows.dedup();

    let mut produced_delegations: Vec<SubstKeyIdentity> =
        refs.subst_produced_delegations(id).map(&deleg_id).collect();
    produced_delegations.sort();
    produced_delegations.dedup();

    SubstKeyOutcome {
        identity,
        outcome: k.outcome,
        converted_args,
        deduced_args,
        root,
        fail,
        rows,
        produced_delegations,
    }
}

fn project_root_slot(slot: &RootSlot, ast: &crate::Ast, names: &DiagNames<'_>) -> OutcomeRootSlot {
    match slot.tag {
        RootTag::NotReached => OutcomeRootSlot::NotReached,
        RootTag::Failed => OutcomeRootSlot::Failed,
        RootTag::Args => {
            let mut s = String::new();
            WrittenRefs::write_root_slot(slot, ast, names, &mut s);
            OutcomeRootSlot::Args(s)
        }
        RootTag::Type => {
            let mut s = String::new();
            WrittenRefs::write_root_slot(slot, ast, names, &mut s);
            OutcomeRootSlot::Type(s)
        }
        RootTag::Expr => {
            let mut s = String::new();
            WrittenRefs::write_root_slot(slot, ast, names, &mut s);
            OutcomeRootSlot::Expr(s)
        }
    }
}

fn project_fail(
    refs: &WrittenRefs,
    sm: &SourceManager,
    main: Option<FileId>,
    id: SubstKeyId,
    f: SubstFail,
    deleg_id: &impl Fn(SubstDelegation) -> SubstKeyIdentity,
) -> OutcomeFail {
    let reason = classify_fail_reason(refs, id, f);
    let entry = f.entry.map(|e| outcome_pos(sm, main, refs.get(e).range.lo));
    let child = refs.subst_fail_child(id).map(deleg_id);
    OutcomeFail { reason, entry, child }
}

/// Maps `f.reason` to its coarse [`OutcomeFailReason`] (spec/ast.md §18.14.12).
///
/// Only call-callee undeclared-name failures collapse into
/// [`OutcomeFailReason::NoViableCallee`]; non-callee undeclared names remain
/// `Diagnostic("sema_undeclared_var_use")` / `Diagnostic("sema_undeclared_use")`.
fn classify_fail_reason(refs: &WrittenRefs, id: SubstKeyId, f: SubstFail) -> OutcomeFailReason {
    match f.reason {
        FailReason::MISMATCH => OutcomeFailReason::Mismatch,
        FailReason::CONSTRAINT => OutcomeFailReason::Constraint,
        FailReason::CHILD => OutcomeFailReason::Child,
        FailReason::MEMO => OutcomeFailReason::Memo,
        _ => {
            let diag = f.reason.diag().expect("valid substitution failure reason");
            match diag {
                DiagId::sema_ovl_no_viable_function_in_call
                | DiagId::sema_no_call_operator
                | DiagId::sema_ovl_no_viable_object_call => OutcomeFailReason::NoViableCallee,
                DiagId::sema_undeclared_var_use | DiagId::sema_undeclared_use
                    if is_call_callee_failure(refs, id, f) =>
                {
                    OutcomeFailReason::NoViableCallee
                }
                _ => OutcomeFailReason::Diagnostic(diag.name()),
            }
        }
    }
}

fn is_call_callee_failure(refs: &WrittenRefs, id: SubstKeyId, f: SubstFail) -> bool {
    let Some(e) = f.entry else { return false };
    let r = refs.get(e);
    if r.role != RefRole::Expr {
        return false;
    }
    if r.extra_flags & REF_DEPENDENT_CALL != 0
        || refs.found_at_definition(e).is_some_and(|found| found.adl())
    {
        return true;
    }
    refs.subst_rows(id)
        .iter()
        .any(|sr| sr.entry == e && (sr.how == RefLookup::Adl || sr.adl.is_some()))
}

fn project_row(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    canon: &DiagNames<'_>,
    sr: &SubstRef,
) -> OutcomeRow {
    let refs = &ast.written_refs;
    let r = refs.get(sr.entry);
    let entry_lo = outcome_pos(sm, main, r.range.lo);
    let entry_hi = outcome_pos(sm, main, r.range.hi);
    let resolution = match sr.entity {
        Some(d) => OutcomeResolution::Entity(outcome_decl(ast, sm, main, canon, d)),
        None if sr.flags & SUBST_DEPENDENT != 0 => OutcomeResolution::Dependent,
        None if sr.flags & SPEC_BUILTIN != 0 => OutcomeResolution::Builtin,
        None => OutcomeResolution::Unresolved,
    };
    let found = sr.found.map(|d| outcome_decl(ast, sm, main, canon, d));
    let naming_class = sr.naming_class.and_then(|nc| {
        if sr.entity.and_then(|e| ast.decls.get(e).ctx()).map(|c| ast.first(c)) == Some(nc) {
            None
        } else {
            Some(outcome_decl(ast, sm, main, canon, nc))
        }
    });
    let missed_class = sr.missed_class.map(|c| outcome_decl(ast, sm, main, canon, c));
    let udir = sr.udir.map(|u| outcome_pos(sm, main, ast.decls.get(u).loc()));
    let routes = match resolution {
        OutcomeResolution::Unresolved => None,
        _ => sr.routes.map(|rs| {
            if refs.route_flags_of(rs) & ROUTES_COMPLETE == 0 {
                OutcomeRoutes::Incomplete
            } else {
                let mut selected: Vec<OutcomeRoute> = refs
                    .routes_of(rs)
                    .iter()
                    .filter(|route| refs.subst_route_selected(sr, route))
                    .map(|route| project_route(ast, sm, main, canon, route))
                    .collect();
                selected.sort();
                selected.dedup();
                OutcomeRoutes::Selected(selected)
            }
        }),
    };
    OutcomeRow {
        entry_lo,
        entry_hi,
        role: r.role,
        resolution,
        found,
        naming_class,
        missed_class,
        udir,
        how: sr.how,
        flags: sr.flags,
        routes,
    }
}

fn project_route(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    canon: &DiagNames<'_>,
    route: &Route,
) -> OutcomeRoute {
    let refs = &ast.written_refs;
    let found = outcome_decl(ast, sm, main, canon, route.found);
    let kind = match route.kind {
        RouteKind::Ordinary { scope, udir, path } => {
            let scope = outcome_decl(ast, sm, main, canon, scope);
            let udir_steps = udir
                .as_ref()
                .map(|p| {
                    refs.udir_path(p)
                        .iter()
                        .map(|&u| project_udir_step(ast, sm, main, canon, u))
                        .collect()
                })
                .unwrap_or_default();
            let steps = refs
                .qual_path_steps(path)
                .iter()
                .filter(|step| !matches!(step, QualStep::Udir(_)))
                .map(|&step| project_qual_step(ast, sm, main, canon, step))
                .collect();
            OutcomeRouteKind::Ordinary { scope, udir: udir_steps, steps }
        }
        RouteKind::AdlNamespace { ns } => {
            OutcomeRouteKind::AdlNamespace { ns: outcome_decl(ast, sm, main, canon, ns) }
        }
        RouteKind::AdlFriend { class } => {
            OutcomeRouteKind::AdlFriend { class: outcome_decl(ast, sm, main, canon, class) }
        }
        RouteKind::Qualified { ns, path } => {
            let ns = outcome_decl(ast, sm, main, canon, ns);
            let steps = refs
                .qual_path_steps(path)
                .iter()
                .map(|&step| project_qual_step(ast, sm, main, canon, step))
                .collect();
            OutcomeRouteKind::Qualified { ns, steps }
        }
        RouteKind::Member { class } => {
            OutcomeRouteKind::Member { class: outcome_decl(ast, sm, main, canon, class) }
        }
    };
    OutcomeRoute { kind, found }
}

fn project_udir_step(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    canon: &DiagNames<'_>,
    dir: DeclId,
) -> OutcomeRouteStep {
    let target = ast.using_target(dir).map(|n| outcome_decl(ast, sm, main, canon, n));
    let pos = outcome_pos(sm, main, ast.decls.get(dir).loc());
    OutcomeRouteStep::Udir { target, pos }
}

fn project_qual_step(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    canon: &DiagNames<'_>,
    step: QualStep,
) -> OutcomeRouteStep {
    match step {
        QualStep::Udir(dir) => project_udir_step(ast, sm, main, canon, dir),
        QualStep::Inline(ns) => OutcomeRouteStep::Inline(outcome_decl(ast, sm, main, canon, ns)),
        QualStep::AnonRecord(rec) => {
            OutcomeRouteStep::AnonRecord(outcome_decl(ast, sm, main, canon, rec))
        }
    }
}

#[expect(clippy::disallowed_methods, reason = "position: cross-image written-refs outcome")]
fn outcome_pos(sm: &SourceManager, main: Option<FileId>, loc: Loc) -> OutcomePos {
    match sm.line_col(sm.spelling_loc(loc)) {
        Some(lc) if Some(lc.file) == main => OutcomePos { file: None, line: lc.line, col: lc.col },
        Some(lc) => {
            let name = sm.file_name(lc.file);
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
            OutcomePos { file: Some(base.to_owned()), line: lc.line, col: lc.col }
        }
        None => OutcomePos { file: None, line: 0, col: 0 },
    }
}

/// Canonical qualified name of a namespace, preserving enclosing inline
/// namespaces and spelling unnamed namespaces as `(anonymous namespace)`.
fn canonical_namespace_name(ast: &crate::Ast, ns: DeclId) -> String {
    let mut chain = Vec::new();
    let mut cur = Some(ast.primary_context(ns));
    while let Some(c) = cur {
        let n = ast.decls.get(c);
        match n.kind() {
            DeclKind::TranslationUnit => break,
            DeclKind::Namespace => {
                let seg = ast
                    .names
                    .simple_spelling(n.name(), ast.symbols())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "(anonymous namespace)".to_owned());
                chain.push(seg);
            }
            _ => {}
        }
        cur = n.ctx();
    }
    chain.reverse();
    chain.join("::")
}

fn outcome_decl(
    ast: &crate::Ast,
    sm: &SourceManager,
    main: Option<FileId>,
    canon: &DiagNames<'_>,
    d: DeclId,
) -> OutcomeDecl {
    let kind = ast.decls.get(d).kind();
    if kind == DeclKind::TranslationUnit {
        return OutcomeDecl { name: "::".to_owned(), pos: None };
    }
    if kind == DeclKind::Namespace {
        return OutcomeDecl { name: canonical_namespace_name(ast, d), pos: None };
    }
    let pos = Some(outcome_pos(sm, main, ast.decls.get(d).loc()));
    if kind == DeclKind::StaticAssert {
        return OutcomeDecl { name: "static_assert".to_owned(), pos };
    }
    if kind == DeclKind::UsingDirective {
        return OutcomeDecl { name: "using-directive".to_owned(), pos };
    }
    let scoped = !matches!(
        kind,
        DeclKind::ParmVar
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
    );
    let mut name = String::new();
    canon.write_decl_name(d, scoped, &mut name);
    if !kind.is_function()
        && let Some((_, info)) = ast.spec_info(d)
    {
        canon.write_spec_args(canon, d, info.print_args, &mut name);
    }
    if name.is_empty() {
        name.push_str("(anonymous)");
    }
    OutcomeDecl { name, pos }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::Ast;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::ids::QualType;
    use crate::names::DeclName;
    use crate::types::{TemplateArg, TypeContext};
    use crate::written_refs::{
        DelegationRole, REF_DEPENDENT, REF_UNRESOLVED, RefQualifier, SubstAccountCommit, WrittenRef,
    };
    use kiln_source::Span;
    use kiln_source::symbol::Interner;

    fn make_ast_and_sm() -> (Ast, SourceManager, FileId) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("main.cpp", "foo bar baz".to_owned()).unwrap();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        (ast, sm, file)
    }

    #[test]
    fn fail_reason_distinguishes_callee_from_non_callee_undeclared() {
        let (mut ast, sm, file) = make_ast_and_sm();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let span = |a, b| Span::new(sm.loc(file, a), sm.loc(file, b));
        let push_dep = |wr: &mut WrittenRefs, lo, hi, extra_flags| {
            wr.push(WrittenRef {
                range: span(lo, hi),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Expr,
                flags: REF_DEPENDENT,
                extra_flags,
                how: RefLookup::None,
            })
            .unwrap()
        };
        let callee_entry = push_dep(&mut ast.written_refs, 0, 3, REF_DEPENDENT_CALL);
        let non_callee_entry = push_dep(&mut ast.written_refs, 4, 7, 0);

        let a_int = ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
        let a_long = ast.types.arg_list(&[TemplateArg::ty(QualType::LONG)]);
        let a_char = ast.types.arg_list(&[TemplateArg::ty(QualType::CHAR)]);
        let tu = ast.tu;
        let mut commit_failed = |args, entry, diag| {
            let row = SubstRef {
                entry,
                entity: None,
                found: None,
                adl: None,
                udir: None,
                naming_class: None,
                missed_class: None,
                routes: None,
                flags: REF_UNRESOLVED,
                how: RefLookup::None,
            };
            ast.written_refs
                .commit_subst_with_account(
                    SubstKind::Alias,
                    SubstOutcome::Failed,
                    tu,
                    args,
                    0,
                    &[row],
                    &[],
                    SubstAccountCommit {
                        unaccounted: 0,
                        failure: Some(SubstFail {
                            entry: Some(entry),
                            child: SubstFail::NO_CHILD,
                            reason: FailReason::diagnostic(diag),
                        }),
                        ..Default::default()
                    },
                )
                .unwrap()
        };

        let k_callee_zero = commit_failed(a_int, callee_entry, DiagId::sema_undeclared_var_use);
        let k_callee_one =
            commit_failed(a_long, callee_entry, DiagId::sema_ovl_no_viable_function_in_call);
        let k_non_callee = commit_failed(a_char, non_callee_entry, DiagId::sema_undeclared_var_use);

        let ctx = ast.written_refs.subst_outcome_context(&ast, &sm, Some(file));
        assert_eq!(
            ctx.key_outcome(k_callee_zero).fail.as_ref().unwrap().reason,
            OutcomeFailReason::NoViableCallee
        );
        assert_eq!(
            ctx.key_outcome(k_callee_one).fail.as_ref().unwrap().reason,
            OutcomeFailReason::NoViableCallee
        );
        assert_eq!(
            ctx.key_outcome(k_non_callee).fail.as_ref().unwrap().reason,
            OutcomeFailReason::Diagnostic("sema_undeclared_var_use")
        );
        assert_eq!(ctx.fail_diagnostic(k_callee_zero), Some("sema_undeclared_var_use"));
        assert_eq!(ctx.fail_diagnostic(k_callee_one), Some("sema_ovl_no_viable_function_in_call"));
        assert_eq!(ctx.fail_diagnostic(k_non_callee), Some("sema_undeclared_var_use"));
    }

    #[test]
    fn outcome_decl_formats_named_unnamed_and_inline_namespaces_without_pos() {
        let (mut ast, sm, file) = make_ast_and_sm();
        let tu = ast.tu;
        let loc = sm.loc(file, 0);

        let sym_outer = ast.symbols().intern("outer");
        let sym_v1 = ast.symbols().intern("v1");
        let sym_inner = ast.symbols().intern("inner");

        let mut b = AstBuilder::new(&mut ast);
        let outer = b.namespace(DeclHead::new(tu, DeclName::ident(sym_outer), loc), false, None);
        let anon = b.namespace(DeclHead::new(outer, DeclName::EMPTY, loc), false, None);
        let inl = b.namespace(DeclHead::new(outer, DeclName::ident(sym_v1), loc), true, None);
        let nested_in_inl =
            b.namespace(DeclHead::new(inl, DeclName::ident(sym_inner), loc), false, None);

        let ctx = ast.written_refs.subst_outcome_context(&ast, &sm, Some(file));
        assert_eq!(ctx.outcome_decl(tu), OutcomeDecl { name: "::".into(), pos: None });
        assert_eq!(ctx.outcome_decl(outer), OutcomeDecl { name: "outer".into(), pos: None });
        assert_eq!(
            ctx.outcome_decl(anon),
            OutcomeDecl { name: "outer::(anonymous namespace)".into(), pos: None }
        );
        assert_eq!(ctx.outcome_decl(inl), OutcomeDecl { name: "outer::v1".into(), pos: None });
        assert_eq!(
            ctx.outcome_decl(nested_in_inl),
            OutcomeDecl { name: "outer::v1::inner".into(), pos: None }
        );
    }

    #[test]
    fn key_outcome_filters_attempts_and_exposes_child_by_identity() {
        let (mut ast, sm, file) = make_ast_and_sm();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let tu = ast.tu;
        let a_int = ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
        let a_long = ast.types.arg_list(&[TemplateArg::ty(QualType::LONG)]);
        let a_char = ast.types.arg_list(&[TemplateArg::ty(QualType::CHAR)]);

        let d_att =
            SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_char, extra: 0 };
        let d_prod =
            SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_long, extra: 0 };

        let k = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Failed,
                tu,
                a_int,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    unaccounted: 0,
                    delegations: &[d_att, d_prod],
                    delegation_roles: &[DelegationRole::Attempt, DelegationRole::Produced],
                    failure: Some(SubstFail { entry: None, child: 1, reason: FailReason::CHILD }),
                    ..Default::default()
                },
            )
            .unwrap();

        let ctx = ast.written_refs.subst_outcome_context(&ast, &sm, Some(file));
        let out = ctx.key_outcome(k);
        assert_eq!(out.produced_delegations, vec![ctx.delegation_identity(d_prod)]);
        assert_eq!(out.fail.as_ref().unwrap().child, Some(ctx.delegation_identity(d_prod)));
        assert_eq!(ctx.key_attempts(k), vec![ctx.delegation_identity(d_att)]);
        assert_eq!(out, ast.written_refs.subst_key_outcome(k, &ast, &sm, Some(file)));
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "pins unreachable/reachable cycles and unplaced classes"
    )]
    fn outcome_index_memo_cycles_and_unplaced_classes() {
        use super::super::{PlaceIncomplete, RefQualifier, RefRole, WrittenRef};
        use kiln_source::Span;

        let (mut ast, sm, file) = make_ast_and_sm();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let tu = ast.tu;
        let a_int = ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
        let a_long = ast.types.arg_list(&[TemplateArg::ty(QualType::LONG)]);
        let a_char = ast.types.arg_list(&[TemplateArg::ty(QualType::CHAR)]);
        let a_short = ast.types.arg_list(&[TemplateArg::ty(QualType::SHORT)]);
        let a_bool = ast.types.arg_list(&[TemplateArg::ty(QualType::BOOL)]);
        let a_float = ast.types.arg_list(&[TemplateArg::ty(QualType::FLOAT)]);
        let a_double = ast.types.arg_list(&[TemplateArg::ty(QualType::DOUBLE)]);

        let lo = sm.unique_file_loc(file, 0).unwrap();
        let w = ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(lo, lo),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            })
            .unwrap();

        let d1 = SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_int, extra: 0 };
        let d2 = SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_long, extra: 0 };
        // Unreachable 2-cycle: k1 -> k2 -> k1 via Produced delegations, no root place.
        let k1 = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_int,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[d2],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        let k2 = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_long,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[d1],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();

        // Reachable 2-cycle: k3 <-> k4, with k3 seeded by a Produced Written place.
        let d3 = SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_char, extra: 0 };
        let d4 = SubstDelegation { kind: SubstKind::Alias, template: tu, args: a_short, extra: 0 };
        let k3 = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_char,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[d4],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        let k4 = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_short,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[d3],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        ast.written_refs.restore_selection_attempt_link_as(
            SelectionPlace::Written(w),
            k3,
            DelegationRole::Produced,
        );

        // Unattached keys carrying distinct PlaceIncomplete reasons stay Unplaced(pi).
        let unplaced_specs = [
            (a_bool, PlaceIncomplete::ClassDefinition),
            (a_float, PlaceIncomplete::UnsweptSpecReplay),
            (a_double, PlaceIncomplete::ConstEval),
        ];
        let mut unplaced_keys = Vec::new();
        for (args, pi) in unplaced_specs {
            let k = ast
                .written_refs
                .commit_subst_with_account(
                    SubstKind::BaseClause,
                    SubstOutcome::Substituted,
                    tu,
                    args,
                    0,
                    &[],
                    &[],
                    SubstAccountCommit::default(),
                )
                .unwrap();
            ast.written_refs.note_place_incomplete(k, pi);
            unplaced_keys.push((k, pi));
        }

        let idx = ast.written_refs.subst_outcome_index();
        // Unreachable cycle: local role is Produced, but least-fixed-point membership is EvidenceOnly.
        assert_eq!(idx.key_role(k1), DelegationRole::Produced);
        assert_eq!(idx.key_role(k2), DelegationRole::Produced);
        assert_eq!(idx.key_membership(k1), KeyOutcomeMembership::EvidenceOnly);
        assert_eq!(idx.key_membership(k2), KeyOutcomeMembership::EvidenceOnly);
        assert!(!idx.key_in_outcome(k1));
        assert!(!idx.key_in_outcome(k2));

        // Reachable cycle: both members are InOutcome.
        assert_eq!(idx.key_membership(k3), KeyOutcomeMembership::InOutcome);
        assert_eq!(idx.key_membership(k4), KeyOutcomeMembership::InOutcome);
        assert!(idx.key_in_outcome(k3));
        assert!(idx.key_in_outcome(k4));
        assert_eq!(
            idx.key_owners(k3),
            &[
                (SubstKeyOwner::Key(k4), DelegationRole::Produced),
                (SubstKeyOwner::Place(SelectionPlace::Written(w)), DelegationRole::Produced),
            ]
        );

        // Unattached keys with PlaceIncomplete stay Unplaced(pi) (unknown, not EvidenceOnly).
        for (k, pi) in unplaced_keys {
            assert!(idx.key_owners(k).is_empty());
            assert_eq!(idx.key_membership(k), KeyOutcomeMembership::Unplaced(pi));
            assert!(!idx.key_in_outcome(k));
        }
    }

    #[test]
    fn outcome_handles_row_order_loc_invalid_first_and_stable_ties() {
        use super::super::{REF_UNRESOLVED, RefQualifier, RefRole, WrittenRef};
        use kiln_source::Span;

        let (mut ast, sm, file) = make_ast_and_sm();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let tu = ast.tu;
        let a_int = ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);

        let l0 = sm.unique_file_loc(file, 0).unwrap();
        let l1 = sm.unique_file_loc(file, 1).unwrap();
        let push_ref = |wr: &mut WrittenRefs, loc: Loc| {
            wr.push(WrittenRef {
                range: Span::new(loc, loc),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Expr,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            })
            .unwrap()
        };
        let w_late = push_ref(&mut ast.written_refs, l1);
        let w_early = push_ref(&mut ast.written_refs, l0);
        let w_invalid = push_ref(&mut ast.written_refs, Loc::INVALID);

        let mk_row = |entry, entity, flags| SubstRef {
            entry,
            entity,
            found: None,
            naming_class: None,
            missed_class: None,
            udir: None,
            adl: None,
            routes: None,
            how: RefLookup::Unqualified,
            flags,
        };
        // Recorded order: late, tie-1 at l0, invalid, tie-2 at l0 (unresolved).
        let rows = [
            mk_row(w_late, Some(tu), 0),
            mk_row(w_early, Some(tu), 0),
            mk_row(w_invalid, Some(tu), 0),
            mk_row(w_early, None, REF_UNRESOLVED),
        ];
        let k = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_int,
                0,
                &rows,
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();

        let h = ast.subst_key_outcome_handles(k, &sm);
        assert_eq!(h.key, k);
        assert_eq!(h.specialization, None);
        let ordered: Vec<(WrittenRefId, bool)> =
            h.rows.iter().map(|r| (ast.subst_row(r.row).entry, r.routes_in_outcome)).collect();
        // Loc::INVALID (None) sorts first, then l0 tie-1 before tie-2 (stable push order), then l1.
        assert_eq!(
            ordered,
            vec![(w_invalid, true), (w_early, true), (w_early, false), (w_late, true)]
        );
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "pins 3-valued least fixed point propagation, precedence, min-discriminant, and fail-closed"
    )]
    fn outcome_index_three_valued_propagation_and_precedence() {
        use super::super::{PlaceIncomplete, RefQualifier, RefRole, WrittenRef};
        use kiln_source::Span;

        let (mut ast, sm, file) = make_ast_and_sm();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let tu = ast.tu;
        let mut args = |qt| ast.types.arg_list(&[TemplateArg::ty(qt)]);
        let a_a = args(QualType::INT);
        let a_b = args(QualType::LONG);
        let a_c = args(QualType::CHAR);
        let a_d = args(QualType::SHORT);
        let a_e = args(QualType::BOOL);
        let a_f = args(QualType::FLOAT);
        let a_g = args(QualType::DOUBLE);
        let a_h = args(QualType::UCHAR);

        let lo = sm.unique_file_loc(file, 0).unwrap();
        let w = ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(lo, lo),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Expr,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            })
            .unwrap();

        let del = |a| SubstDelegation { kind: SubstKind::Alias, template: tu, args: a, extra: 0 };

        // 1. Key produced under an unattached ClassDefinition holder reads Unplaced(ClassDefinition).
        let k_child_under_unplaced = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_b,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();
        let k_unplaced_holder = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::BaseClause,
                SubstOutcome::Substituted,
                tu,
                a_a,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[del(a_b)],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        ast.written_refs.note_place_incomplete(k_unplaced_holder, PlaceIncomplete::ClassDefinition);

        // 2. Key with place_incomplete + ONLY an Attempt attachment reads Unplaced(pi).
        let k_att_with_pi = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::PartialMatch,
                SubstOutcome::Substituted,
                tu,
                a_c,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();
        ast.written_refs.restore_selection_attempt_link_as(
            SelectionPlace::Written(w),
            k_att_with_pi,
            DelegationRole::Attempt,
        );
        ast.written_refs.note_place_incomplete(k_att_with_pi, PlaceIncomplete::UnrecordedSelection);

        // 3. Key reachable from BOTH an Unplaced seed and a real InOutcome seed reads InOutcome.
        let k_shared_in_out = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_d,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();
        let k_in_holder = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_e,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[del(a_d)],
                    delegation_roles: &[DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        ast.written_refs.restore_selection_attempt_link_as(
            SelectionPlace::Written(w),
            k_in_holder,
            DelegationRole::Produced,
        );
        ast.written_refs.note_place_incomplete(k_shared_in_out, PlaceIncomplete::ClassDefinition);

        // 4. Two Unknown seeds (ClassDefinition=8, ConstEval=6) reach k_min_desc -> min discriminant (ConstEval=6).
        //    And a 0-owner key with place_incomplete==None fails closed to Unplaced(Unplaced=0).
        let k_min_desc = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_f,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();
        let k_seed_const_eval = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_g,
                0,
                &[],
                &[],
                SubstAccountCommit {
                    delegations: &[
                        del(a_f),
                        SubstDelegation {
                            kind: SubstKind::BaseClause,
                            template: tu,
                            args: a_a,
                            extra: 0,
                        },
                    ],
                    delegation_roles: &[DelegationRole::Produced, DelegationRole::Produced],
                    ..Default::default()
                },
            )
            .unwrap();
        ast.written_refs.note_place_incomplete(k_seed_const_eval, PlaceIncomplete::ConstEval);
        // k_unplaced_holder (ClassDefinition=8) is reached by k_seed_const_eval (ConstEval=6),
        // yet keeps its OWN ClassDefinition, while k_child_under_unplaced (own None) gets min = ConstEval(6)!
        let k_fail_closed = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                tu,
                a_h,
                0,
                &[],
                &[],
                SubstAccountCommit::default(),
            )
            .unwrap();

        let idx = ast.written_refs.subst_outcome_index();
        assert_eq!(
            idx.key_membership(k_unplaced_holder),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition)
        );
        // k_child_under_unplaced is reached by k_seed_const_eval (6) via k_unplaced_holder (8).
        assert_eq!(
            idx.key_membership(k_child_under_unplaced),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ConstEval)
        );
        assert_eq!(
            idx.key_membership(k_att_with_pi),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::UnrecordedSelection)
        );
        assert_eq!(idx.key_membership(k_shared_in_out), KeyOutcomeMembership::InOutcome);
        assert!(idx.key_in_outcome(k_shared_in_out));
        assert_eq!(
            idx.key_membership(k_min_desc),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ConstEval)
        );
        assert_eq!(
            idx.key_membership(k_fail_closed),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::Unplaced)
        );
        assert!(!idx.key_in_outcome(k_fail_closed));
    }
}
