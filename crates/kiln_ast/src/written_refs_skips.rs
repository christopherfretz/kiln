//! What a substitution skipped (spec/ast.md §18.14.15, WP-5745).
//!
//! A key's account counts the names of its pattern that have no recorded
//! result. Some of them were never looked up: the substitution failed
//! before it reached them, or a constraint was decided without them. The
//! answer is right without their results, and yet an edit can change what
//! they would find. This table names the skipped places kiln found, each with
//! the reason it was skipped, so a reader can tell such a key from one kiln
//! could not account for. A key with a place here that counts
//! ([`SkipReason::counts`]) is never certified. The reverse does not hold:
//! §18.14.15, "Known false certificates", names the programs in which a place is missed.

use std::fmt::Write as _;

use kiln_source::{Loc, SourceManager};

use super::{SUBST_UNACCOUNTED_MAX, SubstDelegation, SubstKeyId, WrittenRefId, WrittenRefs};

/// Why a name was not looked up. [`Self::Unknown`] is the answer of every
/// place that cannot tell; the other reasons are claims.
/// [`Self::NeedsFailedOperand`] is only as good as the place of the failure,
/// which can be a guess (spec/ast.md §18.14.15, "Known false certificates").
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, kiln_snap::Snap)]
#[repr(u8)]
pub enum SkipReason {
    /// Not classified.
    #[default]
    Unknown = 0,
    /// A later element of a pack expansion in a template argument list or a
    /// parameter list, after the element that failed.
    PackElement = 1,
    /// The right operand of an unsatisfied `&&` of a constraint, skipped as
    /// a whole.
    Conjunct = 2,
    /// The right operand of a satisfied `||` of a constraint, skipped as a
    /// whole.
    Disjunct = 3,
    /// The branch dropped by an `if constexpr` whose condition no longer
    /// depends on a parameter. Reserved.
    DiscardedStatement = 4,
    /// An argument of a concept-id that only a skipped part uses. Reserved.
    ConceptArgument = 5,
    /// An element of a fold-expression after the one that decided.
    FoldElement = 6,
    /// An operand of `&&`, `||` or `?:` inside one atomic constraint.
    /// Reserved.
    AtomOperand = 7,
    /// A dropped branch in a generic lambda whose condition still depends on
    /// a parameter. Reserved.
    DiscardedInLambda = 8,
    /// The rest of the expression that failed. Reserved.
    RestOfExpression = 9,
    /// A later requirement of the requires-expression. Reserved.
    LaterRequirement = 10,
    /// The rest of a candidate's trial. Reserved.
    RestOfTrial = 11,
    /// The rest of a deduction. Reserved.
    RestOfDeduction = 12,
    /// A later part of the declaration of a function template, for the closed
    /// list of failures and forms of spec/ast.md §18.14.15.
    RestOfDeclaration = 13,
    /// A part behind a failure that is nothing but a template parameter with
    /// `const`, `volatile`, pointers and references around it, or, in a
    /// constraint, the arguments of a member call in which no class can take
    /// part (spec/ast.md §18.14.15). It instantiates nothing, so it is listed
    /// and not counted.
    ParameterOnly = 14,
    /// The lookup of an operator with the recorded failure inside one of its
    /// operands: without that operand there is nothing to look up for.
    NeedsFailedOperand = 15,
    /// No skipped place: a type trait whose evaluation gave the key a counted
    /// miss, a class it completed above all ([`Self::is_miss`]).
    MissInTrait = 16,
    /// No skipped place: an expression whose value the key read and that has
    /// no key of its own ([`Self::is_miss`]).
    MissInValue = 17,
    /// No skipped place: a requirement of a requires-expression whose check
    /// gave the key a counted miss ([`Self::is_miss`]).
    MissInRequirement = 18,
    /// No skipped place: an atomic constraint whose check gave the key a
    /// counted miss ([`Self::is_miss`]).
    MissInConstraint = 19,
    /// No skipped place, and never stored: the template of a key with a
    /// counted miss that has none of the places above ([`Self::is_miss`]).
    MissInKey = 20,
}

impl SkipReason {
    /// Every reason, by discriminant.
    pub const ALL: [SkipReason; 21] = [
        Self::Unknown,
        Self::PackElement,
        Self::Conjunct,
        Self::Disjunct,
        Self::DiscardedStatement,
        Self::ConceptArgument,
        Self::FoldElement,
        Self::AtomOperand,
        Self::DiscardedInLambda,
        Self::RestOfExpression,
        Self::LaterRequirement,
        Self::RestOfTrial,
        Self::RestOfDeduction,
        Self::RestOfDeclaration,
        Self::ParameterOnly,
        Self::NeedsFailedOperand,
        Self::MissInTrait,
        Self::MissInValue,
        Self::MissInRequirement,
        Self::MissInConstraint,
        Self::MissInKey,
    ];

    /// The reason of discriminant `b`.
    pub fn from_u8(b: u8) -> Option<SkipReason> {
        Self::ALL.get(usize::from(b)).copied()
    }

    /// Whether a place skipped for this reason counts as skipped: not when
    /// nothing in it could be looked up or instantiated, nor when it stands
    /// behind a recorded failure that ends the substitution for every
    /// supported compiler ([`Self::is_behind_failure`]).
    pub const fn counts(self) -> bool {
        !matches!(self, Self::ParameterOnly) && !self.is_behind_failure() && !self.is_miss()
    }

    /// Whether the word belongs to a counted miss (`unaccounted-misses`) and
    /// not to a skipped place: where a result was read whose own lookups are
    /// not all on record (spec/ast.md §18.14.15, "Where a miss stands"). The
    /// miss is in the key's account already.
    pub const fn is_miss(self) -> bool {
        matches!(
            self,
            Self::MissInTrait
                | Self::MissInValue
                | Self::MissInRequirement
                | Self::MissInConstraint
                | Self::MissInKey
        )
    }

    /// Whether the word of a counted miss names only the part of the pattern
    /// it was taken in. It gives way to a word for what was read at the same
    /// position.
    pub const fn is_miss_part(self) -> bool {
        matches!(self, Self::MissInValue | Self::MissInRequirement | Self::MissInConstraint)
    }

    /// Whether the word says that the place stands behind a failure the key
    /// records and that no lookup in it takes place then (spec/ast.md
    /// §18.14.15, "Behind a failure").
    pub const fn is_behind_failure(self) -> bool {
        matches!(self, Self::PackElement | Self::RestOfDeclaration | Self::NeedsFailedOperand)
    }

    /// The word the dump prints.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::PackElement => "pack-element-after-failed",
            Self::Conjunct => "conjunct-after-unsatisfied",
            Self::Disjunct => "disjunct-after-satisfied",
            Self::DiscardedStatement => "discarded-statement",
            Self::ConceptArgument => "concept-argument-of-skipped",
            Self::FoldElement => "fold-element-after-deciding",
            Self::AtomOperand => "atom-operand-after-deciding",
            Self::DiscardedInLambda => "discarded-in-dependent-lambda",
            Self::RestOfExpression => "rest-of-expression",
            Self::LaterRequirement => "later-requirement",
            Self::RestOfTrial => "rest-of-trial",
            Self::RestOfDeduction => "rest-of-deduction",
            Self::RestOfDeclaration => "rest-of-declaration",
            Self::ParameterOnly => "parameter-only",
            Self::NeedsFailedOperand => "needs-failed-operand",
            Self::MissInTrait => "miss-in-trait",
            Self::MissInValue => "miss-in-value",
            Self::MissInRequirement => "miss-in-requirement",
            Self::MissInConstraint => "miss-in-constraint",
            Self::MissInKey => "miss-in-key",
        }
    }
}

/// The failed requirement at which the check of a requires-expression ended,
/// the first one when several evaluations of it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SkipStop {
    /// Its first token, behind `requires` or `{`.
    pub at: Loc,
    /// Its number among the requirements as written, from 1; 0 when a
    /// parameter failed, with the start of the expression as `at`.
    pub ordinal: u32,
}

/// One written place a key skipped, or the place of a counted miss
/// ([`SkipReason::is_miss`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct SkippedName {
    /// The pattern entry; `None` for a skipped operand without a dependent
    /// name of its own (`B<T>` in `A<T> || B<T>`).
    pub entry: Option<WrittenRefId>,
    /// Where the operand starts, when it has no entry.
    pub at: Loc,
    /// Why it was skipped.
    pub reason: SkipReason,
    /// The key's stop it stands behind, as its number in
    /// [`SkipCommit::stops`] from 1; 0 for none.
    pub stop: u16,
}

impl SkippedName {
    /// Entry `entry`, skipped because of `reason`.
    pub fn entry(entry: WrittenRefId, reason: SkipReason) -> SkippedName {
        SkippedName { entry: Some(entry), at: Loc::INVALID, reason, stop: 0 }
    }

    /// An operand at `at` without a dependent name of its own.
    pub fn operand(at: Loc, reason: SkipReason) -> SkippedName {
        SkippedName { entry: None, at, reason, stop: 0 }
    }
}

/// What a committing key hands to the table: its skipped places, once each.
#[derive(Clone, Copy, Debug, Default)]
pub struct SkipCommit<'a> {
    /// The skipped places, then the places of the counted misses.
    pub names: &'a [SkippedName],
    /// The failed requirements that some of `names` stand behind.
    pub stops: &'a [SkipStop],
    /// The names that were looked up and left no row.
    pub unrecorded: u32,
    /// How much of the key's stored `unaccounted` count was added for
    /// `names`: the skipped places that no other part of the account
    /// counts.
    pub charged: u16,
}

impl SkipCommit<'_> {
    /// Whether there is nothing to keep.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.unrecorded == 0 && self.charged == 0
    }
}

/// Whether a carried record's stops are sound: each place names none or one
/// of the `count` stops (`places`, [`SkippedName::stop`]), and each of them
/// has a place.
pub fn stops_ok(places: impl Iterator<Item = u16>, count: usize) -> bool {
    let mut used = vec![false; count + 1];
    used[0] = true;
    for stop in places {
        match used.get_mut(usize::from(stop)) {
            Some(u) => *u = true,
            None => return false,
        }
    }
    used.into_iter().all(|u| u)
}

/// Why a substitution that a key's evaluation reached is exempt from its
/// certificate (spec/ast.md §18.14.11): both kinds are made by the completion
/// of a class.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub enum ExemptReason {
    /// It was made for the condition of a `static_assert` of the class.
    StaticAssert = 0,
    /// It was made for the type of a member alias or member alias template,
    /// and the key does not read that member.
    UnreadMember = 1,
}

impl ExemptReason {
    /// Every reason, in the order of its number.
    pub const ALL: [ExemptReason; 2] = [Self::StaticAssert, Self::UnreadMember];

    /// The word the dump prints.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::StaticAssert => "static-assert",
            Self::UnreadMember => "unread-member",
        }
    }
}

/// A key that another key's evaluation reached at an exempt place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct ExemptReach {
    /// The key that was reached.
    pub target: SubstDelegation,
    /// Why it is exempt.
    pub reason: ExemptReason,
}

/// One key's stored record: its run of skipped places and two counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(super) struct KeySkipRec {
    /// The start of the key's run in the pool of skipped places.
    pub(super) lo: u32,
    /// The length of the run.
    pub(super) len: u32,
    /// [`SkipCommit::unrecorded`].
    pub(super) unrecorded: u32,
    /// [`SkipCommit::charged`].
    pub(super) charged: u16,
    /// The length of the key's run in the pool of stops.
    pub(super) stops: u16,
    /// The start of that run.
    pub(super) stop_lo: u32,
}

/// What a key skipped, and what it could not record
/// ([`WrittenRefs::subst_skips`]).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySkips {
    /// The written places that were never looked up, as far as kiln found
    /// them (spec/ast.md §18.14.15, "Known false certificates"); `None` when it cannot
    /// count them, to be read as more than 0.
    pub skipped: Option<u32>,
    /// The names that were looked up and left no row; `None` as above.
    pub unrecorded: Option<u32>,
    /// The skipped places by reason, in the order of [`SkipReason`]; the
    /// counts add up to `skipped`.
    pub reasons: Vec<(SkipReason, u32)>,
    /// The places left out that are nothing but a template parameter
    /// ([`SkipReason::ParameterOnly`]). They are not in `skipped` and do not
    /// keep a key from being certified.
    pub parameter_only: u32,
    /// The places left out behind a failure the key records
    /// ([`SkipReason::is_behind_failure`]). They are not in `skipped` and do
    /// not keep a key from being certified.
    pub behind_failure: u32,
}

impl WrittenRefs {
    /// Stores `skips` for key `id` (nothing for an empty record).
    pub(super) fn set_subst_skips(&mut self, id: SubstKeyId, skips: SkipCommit<'_>) {
        if skips.is_empty() {
            return;
        }
        debug_assert!(skips.names.is_sorted_by_key(|n| n.reason.is_miss()), "misses go last");
        let pool = &mut self.subst.skipped_names;
        let lo = u32::try_from(pool.len()).expect("skipped-name table exhausted");
        let len = u32::try_from(skips.names.len()).expect("skipped-name table exhausted");
        pool.extend_from_slice(skips.names);
        let pool = &mut self.subst.skip_stops;
        let stop_lo = u32::try_from(pool.len()).expect("skip-stop table exhausted");
        // No place names a stop past the numbers a place can hold.
        let stops = u16::try_from(skips.stops.len()).unwrap_or(u16::MAX);
        pool.extend_from_slice(&skips.stops[..usize::from(stops)]);
        let (unrecorded, charged) = (skips.unrecorded, skips.charged);
        let rec = KeySkipRec { lo, len, unrecorded, charged, stops, stop_lo };
        self.subst.key_skips.insert(id, rec);
    }

    /// Stores the keys that the evaluation of key `id` reached at an exempt
    /// place.
    pub fn set_subst_exempt(&mut self, id: SubstKeyId, reached: &[ExemptReach]) {
        if !reached.is_empty() {
            self.subst.key_exempt.insert(id, reached.into());
        }
    }

    /// The keys the evaluation of key `id` reached at an exempt place, as
    /// stored: whether one counts depends on the unit that reads it.
    pub fn subst_exempt_reaches(&self, id: SubstKeyId) -> &[ExemptReach] {
        self.subst.key_exempt.get(&id).map_or(&[], |r| r)
    }

    /// The keys the certificate of key `id` leaves out, by reason: those its
    /// evaluation reached at an exempt place (§18.14.11) and that are not
    /// certified, or not in this unit's table and not provably free of
    /// lookups. Nothing for a key without a certificate. `certified` is
    /// [`Self::subst_certified`].
    pub fn subst_exempt(
        &self,
        ast: &crate::Ast,
        certified: &[bool],
        id: SubstKeyId,
    ) -> Vec<(ExemptReason, u32)> {
        if !certified[id.index()] {
            return Vec::new();
        }
        let reached = self.subst_exempt_reaches(id);
        let open = |d: SubstDelegation| match self.subst_delegation_key(d) {
            Some(k) => !certified[k.index()],
            None => !self.is_delegation_trivial(ast, d),
        };
        ExemptReason::ALL
            .into_iter()
            .map(|r| (r, reached.iter().filter(|e| e.reason == r && open(e.target)).count() as u32))
            .filter(|&(_, n)| n != 0)
            .collect()
    }

    /// The places key `id` itself skipped.
    pub fn subst_skipped_names(&self, id: SubstKeyId) -> &[SkippedName] {
        let places = self.subst_key_places(id);
        &places[..places.partition_point(|n| !n.reason.is_miss())]
    }

    /// Where the counted misses of key `id` (`unaccounted-misses`) stand:
    /// the places its run could tell, or else the declaration that the key's
    /// text names ([`Self::subst_key_origin`]) with
    /// [`SkipReason::MissInKey`]. Empty exactly for a key without a counted
    /// miss.
    pub fn subst_miss_places(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        id: SubstKeyId,
    ) -> Vec<SkippedName> {
        if self.subst_misses(id) == 0 {
            return Vec::new();
        }
        let places = self.subst_key_places(id);
        let known = &places[places.partition_point(|n| !n.reason.is_miss())..];
        if known.is_empty() {
            let at = ast.decls.get(self.subst_key_origin(ast, sm, id)).loc();
            vec![SkippedName::operand(at, SkipReason::MissInKey)]
        } else {
            known.to_vec()
        }
    }

    /// The stored places of key `id`: [`Self::subst_skipped_names`], then
    /// those of its counted misses.
    pub fn subst_key_places(&self, id: SubstKeyId) -> &[SkippedName] {
        self.subst.key_skips.get(&id).map_or(&[], |r| {
            &self.subst.skipped_names[r.lo as usize..r.lo as usize + r.len as usize]
        })
    }

    /// The failed requirements that key `id`'s own skipped places stand
    /// behind ([`SkippedName::stop`]).
    pub fn subst_skip_stops(&self, id: SubstKeyId) -> &[SkipStop] {
        self.subst.key_skips.get(&id).map_or(&[], |r| {
            &self.subst.skip_stops[r.stop_lo as usize..r.stop_lo as usize + usize::from(r.stops)]
        })
    }

    /// The names key `id` looked up without leaving a row.
    pub fn subst_unrecorded(&self, id: SubstKeyId) -> u32 {
        self.subst.key_skips.get(&id).map_or(0, |r| r.unrecorded)
    }

    /// How much of key `id`'s `unaccounted` count stands for skipped places
    /// that nothing else in its account counts.
    pub fn subst_skip_charge(&self, id: SubstKeyId) -> u16 {
        self.subst.key_skips.get(&id).map_or(0, |r| r.charged)
    }

    /// Key `id`'s account without the skipped places that nothing else in it
    /// counts: what the substitution reached and could not account for. The
    /// account of a repeat is compared with it, and a key that already holds
    /// an edge to `id` reads it, because the skip shows at `id` itself.
    pub fn subst_lookup_account(&self, id: SubstKeyId) -> Option<u16> {
        let n = self.subst_key(id).unaccounted()?;
        Some(if n == 0 { 0 } else { n.saturating_sub(self.subst_skip_charge(id)) })
    }

    /// The keys `id` relies on that are not in this unit's table and are not
    /// provably free of lookups: left out of a module image, made by a
    /// prefix without keys, dropped by a rollback, or not committed yet.
    fn subst_absent_targets(&self, ast: &crate::Ast, id: SubstKeyId) -> u32 {
        let absent = |&&d: &&SubstDelegation| {
            self.subst_delegation_key(d).is_none() && !self.is_delegation_trivial(ast, d)
        };
        self.subst_delegations(id).iter().filter(absent).count() as u32
    }

    /// The places key `id` itself left out that are nothing but a template
    /// parameter ([`SkipReason::ParameterOnly`]).
    pub fn subst_parameter_only(&self, id: SubstKeyId) -> u32 {
        let plain = |n: &&SkippedName| n.reason == SkipReason::ParameterOnly;
        self.subst_skipped_names(id).iter().filter(plain).count() as u32
    }

    /// The places key `id` itself left out behind a failure it records
    /// ([`SkipReason::is_behind_failure`]).
    pub fn subst_behind_failure(&self, id: SubstKeyId) -> u32 {
        let behind = |n: &&SkippedName| n.reason.is_behind_failure();
        self.subst_skipped_names(id).iter().filter(behind).count() as u32
    }

    /// How many of the places key `id` itself skipped count.
    fn subst_counted_skips(&self, id: SubstKeyId) -> u32 {
        self.subst_skipped_names(id).iter().filter(|n| n.reason.counts()).count() as u32
    }

    /// What key `id` skipped and what it could not record; `None` when it
    /// looked up and recorded everything itself. A relied-on key that is not
    /// in this unit's table counts as one skipped place of `id` with
    /// [`SkipReason::Unknown`], unless it is provably free of lookups
    /// ([`Self::is_delegation_trivial`]); it is counted afresh at each call,
    /// so a key committed later takes it back. A relied-on key that is in
    /// the table answers for itself.
    pub fn subst_skips(&self, ast: &crate::Ast, id: SubstKeyId) -> Option<KeySkips> {
        if self.subst_key(id).unaccounted().is_none() {
            return Some(KeySkips {
                skipped: None,
                unrecorded: None,
                reasons: Vec::new(),
                parameter_only: 0,
                behind_failure: 0,
            });
        }
        let names = self.subst_skipped_names(id);
        let mut counts = [0u32; SkipReason::ALL.len()];
        for n in names {
            counts[n.reason as usize] += 1;
        }
        let absent = self.subst_absent_targets(ast, id);
        counts[SkipReason::Unknown as usize] += absent;
        let skipped = self.subst_counted_skips(id) + absent;
        let parameter_only = self.subst_parameter_only(id);
        let behind_failure = self.subst_behind_failure(id);
        let unrecorded = self.subst_unrecorded(id);
        (skipped + unrecorded + parameter_only + behind_failure != 0).then(|| KeySkips {
            skipped: Some(skipped),
            unrecorded: Some(unrecorded),
            reasons: SkipReason::ALL
                .into_iter()
                .filter(|&r| r.counts() && counts[r as usize] != 0)
                .map(|r| (r, counts[r as usize]))
                .collect(),
            parameter_only,
            behind_failure,
        })
    }

    /// Per key, whether skipped places are the only thing that keeps it from
    /// being certified ([`Self::subst_certified`]), here and in every key it
    /// relies on. Never true for a certified key, nor when a relied-on key is
    /// not in the table: nobody can say what else that one lacks.
    pub fn subst_text_only(&self, ast: &crate::Ast) -> Vec<bool> {
        let certified = self.subst_certified(ast);
        let mut relied_by: Vec<Vec<u32>> = vec![Vec::new(); certified.len()];
        let _ = self.subst_reliance(ast, |r, t| relied_by[t].push(r as u32));
        let mut ok: Vec<bool> = self
            .subst_keys()
            .map(|(id, k)| {
                k.unaccounted().is_some_and(|n| {
                    let skipped = self.subst_counted_skips(id);
                    n != SUBST_UNACCOUNTED_MAX
                        && u32::from(n) <= skipped
                        && self.subst_unrecorded(id) == 0
                        && self.subst_absent_targets(ast, id) == 0
                        && !self.subst_diverged(id)
                })
            })
            .collect();
        let mut work: Vec<usize> = (0..ok.len()).filter(|&i| !ok[i]).collect();
        while let Some(t) = work.pop() {
            for &r in &relied_by[t] {
                let r = r as usize;
                if ok[r] {
                    ok[r] = false;
                    work.push(r);
                }
            }
        }
        ok.iter().zip(&certified).map(|(&ok, &cert)| ok && !cert).collect()
    }

    /// Per key, whether a key it relies on, directly or not, is in the table
    /// and has skipped places.
    pub fn subst_relies_on_skips(&self, ast: &crate::Ast) -> Vec<bool> {
        let n = self.subst_key_len();
        let mut relied_by: Vec<Vec<u32>> = vec![Vec::new(); n];
        let _ = self.subst_reliance(ast, |r, t| relied_by[t].push(r as u32));
        let mut through = vec![false; n];
        let mut work: Vec<usize> = self
            .subst_keys()
            .filter(|&(id, _)| self.subst_skips(ast, id).is_some_and(|s| s.skipped != Some(0)))
            .map(|(id, _)| id.index())
            .collect();
        while let Some(t) = work.pop() {
            for &r in &relied_by[t] {
                let r = r as usize;
                if !through[r] {
                    through[r] = true;
                    work.push(r);
                }
            }
        }
        through
    }

    /// The lines of key `id` about skipped places (§18.14.6), `text_only`
    /// and `through` the verdicts of [`Self::subst_text_only`] and
    /// [`Self::subst_relies_on_skips`].
    pub(super) fn dump_skip_lines(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        key: &str,
        (text_only, through): (bool, bool),
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let skips = self.subst_skips(ast, id);
        let n = |c: Option<u32>| c.map_or("?".to_owned(), |c| c.to_string());
        let (skipped, unrecorded) =
            skips.as_ref().map_or((Some(0), Some(0)), |s| (s.skipped, s.unrecorded));
        if through || (skipped, unrecorded) != (Some(0), Some(0)) {
            let _ = writeln!(
                out,
                "keys  {key} skipped={} unrecorded={} text-only={} through={}",
                n(skipped),
                n(unrecorded),
                u8::from(text_only),
                u8::from(through)
            );
        }
        for (reason, count) in skips.map(|s| s.reasons).unwrap_or_default() {
            let _ = writeln!(out, "keys  {key} skipped-reason={}:{count}", reason.spelling());
        }
        let after: Vec<String> = self
            .subst_skip_stops(id)
            .iter()
            .map(|s| format!("{}#{}", pos(s.at), s.ordinal))
            .collect();
        // By the text, as the places below: the order of two locations in
        // macro text or in two files is another one in a module image.
        let mut sorted: Vec<&String> = after.iter().collect();
        sorted.sort_unstable();
        for s in sorted {
            let _ = writeln!(out, "keys  {key} skipped-after={s}");
        }
        let mut at: Vec<String> = self
            .subst_skipped_names(id)
            .iter()
            .map(|s| {
                let loc = s.entry.map_or(s.at, |e| self.get(e).range.lo);
                let mut l =
                    format!("keys  {key} skipped-at={} reason={}", pos(loc), s.reason.spelling());
                if let Some(a) = usize::from(s.stop).checked_sub(1).and_then(|i| after.get(i)) {
                    let _ = write!(l, " after={a}");
                }
                l
            })
            .collect();
        at.sort();
        for l in at {
            out.push_str(&l);
            out.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decl::{DeclFlags, DeclKind, DeclMisc, NewDecl, Payload};
    use crate::ids::{ArgListId, DeclId};
    use crate::names::DeclName;
    use crate::written_refs::{
        REF_DEPENDENT, RefLookup, RefQualifier, RefRole, SubstAccountCommit, SubstKind,
        SubstOutcome, WrittenRef,
    };
    use kiln_source::Span;

    fn ast() -> crate::Ast {
        let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
        let mut ast = crate::Ast::new(interner, crate::types::TypeContext::default());
        // `commit` names declaration 7 as the template.
        while ast.decls.len() < 8 {
            let head = NewDecl {
                kind: DeclKind::Empty,
                flags: DeclFlags::empty(),
                misc: DeclMisc::new(),
                name: DeclName::EMPTY,
                ctx: None,
                loc: Loc::INVALID,
                ty: None,
            };
            ast.decls.push(head, Payload::None(0));
        }
        ast
    }

    fn table() -> WrittenRefs {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_keys_on(true);
        t
    }

    fn entry(t: &mut WrittenRefs) -> WrittenRefId {
        t.push(WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags: REF_DEPENDENT,
            extra_flags: 0,
            how: RefLookup::None,
        })
        .expect("on")
    }

    fn commit(
        t: &mut WrittenRefs,
        n: u32,
        delegations: &[SubstDelegation],
        unaccounted: u16,
        skips: SkipCommit<'_>,
    ) -> SubstKeyId {
        t.commit_subst_with_account(
            SubstKind::Satisfaction,
            SubstOutcome::Unsatisfied,
            DeclId::new(7),
            ArgListId::new(n),
            0,
            &[],
            &[],
            SubstAccountCommit { unaccounted, delegations, skips, ..SubstAccountCommit::default() },
        )
        .expect("a new key")
    }

    #[test]
    fn reasons_round_trip() {
        for (i, r) in SkipReason::ALL.into_iter().enumerate() {
            assert_eq!(r as usize, i);
            assert_eq!(SkipReason::from_u8(i as u8), Some(r));
        }
        assert_eq!(SkipReason::from_u8(SkipReason::ALL.len() as u8), None);
        let mut words: Vec<_> = SkipReason::ALL.iter().map(|r| r.spelling()).collect();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), SkipReason::ALL.len());
        assert_eq!(SkipReason::default(), SkipReason::Unknown);
    }

    /// A skipped place, an unrecorded name and a relied-on skip each deny
    /// the certificate, and each says so in its own field.
    #[test]
    fn skips_deny_the_certificate() {
        let ast = ast();
        let mut t = table();
        let w = entry(&mut t);
        let names = [
            SkippedName::entry(w, SkipReason::Conjunct),
            SkippedName::operand(Loc::from_raw(9), SkipReason::Unknown),
        ];
        let skipping = commit(
            &mut t,
            1,
            &[],
            2,
            SkipCommit { names: &names, stops: &[], unrecorded: 0, charged: 2 },
        );
        let edge = t.subst_key(skipping).delegation();
        let caller = commit(&mut t, 2, &[edge], 0, SkipCommit::default());
        let clean = commit(&mut t, 3, &[], 0, SkipCommit::default());
        // The account says 0 here: the unrecorded name alone denies it.
        let gap = commit(
            &mut t,
            4,
            &[],
            0,
            SkipCommit { names: &[], stops: &[], unrecorded: 1, charged: 0 },
        );
        let uncounted =
            commit(&mut t, 5, &[], super::super::SUBST_NO_ACCOUNT, SkipCommit::default());

        let ids = [skipping, caller, clean, gap, uncounted];
        let of = |v: Vec<bool>| ids.map(|i| v[i.index()]);
        assert_eq!(of(t.subst_certified(&ast)), [false, false, true, false, false]);
        assert_eq!(of(t.subst_text_only(&ast)), [true, true, false, false, false]);
        assert_eq!(of(t.subst_relies_on_skips(&ast)), [false, true, false, false, false]);
        assert_eq!(t.subst_lookup_account(skipping), Some(0));
        assert_eq!(t.subst_key(skipping).unaccounted(), Some(2));
        assert_eq!(
            t.subst_skips(&ast, skipping),
            Some(KeySkips {
                skipped: Some(2),
                unrecorded: Some(0),
                reasons: vec![(SkipReason::Unknown, 1), (SkipReason::Conjunct, 1)],
                parameter_only: 0,
                behind_failure: 0,
            })
        );
        assert_eq!(t.subst_skipped_names(skipping), names);
        assert_eq!(t.subst_skips(&ast, caller), None);
        assert_eq!(t.subst_skips(&ast, clean), None);
        let s = t.subst_skips(&ast, gap).expect("a record");
        assert_eq!((s.skipped, s.unrecorded), (Some(0), Some(1)));
        let s = t.subst_skips(&ast, uncounted).expect("no account");
        assert_eq!((s.skipped, s.unrecorded), (None, None));
    }

    /// The charges of skipped places (WP-5745) and of a bare missing place
    /// (WP-5838) add up, neither is taken back, and each is set aside where
    /// the other is.
    #[test]
    fn a_skip_and_a_missing_place_both_charge() {
        let mut t = table();
        let w = entry(&mut t);
        let names = [SkippedName::entry(w, SkipReason::Unknown)];
        let skips = SkipCommit { names: &names, stops: &[], unrecorded: 0, charged: 1 };
        let key = commit(&mut t, 1, &[], 1, skips);
        assert!(!t.subst_rows_accounted(key) && t.subst_reached_accounted(key));
        t.note_place_incomplete(key, crate::written_refs::PlaceIncomplete::Unplaced);
        assert_eq!(t.subst_key(key).unaccounted(), Some(2));
        assert_eq!(t.subst_lookup_account(key), Some(1));
        assert!(!t.subst_rows_accounted(key) && t.subst_reached_accounted(key));
        t.mark_subst_diverged(key);
        assert!(!t.subst_reached_accounted(key));
        t.adjust_subst_unaccounted(key, -100);
        assert_eq!(t.subst_key(key).unaccounted(), Some(3));
    }

    /// A place that is nothing but a template parameter is listed, and
    /// neither counts nor denies the certificate.
    #[test]
    fn parameter_only_is_listed_and_not_counted() {
        let ast = ast();
        let mut t = table();
        let arm = entry(&mut t);
        let plain = SkippedName::operand(Loc::from_raw(9), SkipReason::ParameterOnly);
        let both = [SkippedName::entry(arm, SkipReason::Conjunct), plain];
        let one = SkipCommit { names: &both[1..], stops: &[], unrecorded: 0, charged: 0 };
        let a = commit(&mut t, 1, &[], 0, one);
        let edge = t.subst_key(a).delegation();
        let up = commit(&mut t, 2, &[edge], 0, SkipCommit::default());
        let two = SkipCommit { names: &both, stops: &[], unrecorded: 0, charged: 1 };
        let b = commit(&mut t, 3, &[], 1, two);
        let of = |v: Vec<bool>| [a, up, b].map(|i| v[i.index()]);
        assert_eq!(of(t.subst_certified(&ast)), [true, true, false]);
        assert_eq!(of(t.subst_text_only(&ast)), [false, false, true]);
        assert_eq!(of(t.subst_relies_on_skips(&ast)), [false; 3]);
        let got = t.subst_skips(&ast, a).expect("a record");
        assert_eq!((got.skipped, got.reasons.len(), got.parameter_only), (Some(0), 0, 1));
        assert_eq!(t.subst_skipped_names(a), [plain]);
        let got = t.subst_skips(&ast, b).expect("a record");
        assert_eq!(got.skipped, Some(1));
        assert_eq!(got.reasons, [(SkipReason::Conjunct, 1)]);
        assert_eq!(got.parameter_only, 1);
        // Behind a recorded failure at which every compiler stops: the same.
        let behind = [SkippedName::entry(arm, SkipReason::RestOfDeclaration)];
        let c = commit(
            &mut t,
            4,
            &[],
            0,
            SkipCommit { names: &behind, stops: &[], unrecorded: 0, charged: 0 },
        );
        assert!(t.subst_certified(&ast)[c.index()]);
        let got = t.subst_skips(&ast, c).expect("a record");
        assert_eq!((got.skipped, got.reasons.len(), got.behind_failure), (Some(0), 0, 1));
    }

    /// A relied-on key that is not in the table is one unknown skipped place
    /// of the reader, and denies the text-only verdict to it and to every
    /// key that relies on it; committed later, it takes both back.
    #[test]
    fn absent_targets() {
        let ast = ast();
        let mut t = table();
        let arm = entry(&mut t);
        let names = [SkippedName::entry(arm, SkipReason::Conjunct)];
        let one = SkipCommit { names: &names, stops: &[], unrecorded: 0, charged: 1 };
        let edge = SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: DeclId::new(7),
            args: ArgListId::new(9),
            extra: 0,
        };
        // The absent key is part of the first account, and of neither other:
        // the second has a plain miss in its place.
        let a = commit(&mut t, 1, &[edge], 2, one);
        t.note_subst_unlinked_delegation(a, edge);
        let b = commit(&mut t, 2, &[edge], 2, one);
        let up = t.subst_key(a).delegation();
        let c = commit(&mut t, 3, &[up], 0, SkipCommit::default());
        let of = |v: Vec<bool>| [a, b, c].map(|i| v[i.index()]);
        assert_eq!(of(t.subst_text_only(&ast)), [false; 3]);
        let got = t.subst_skips(&ast, a).expect("a record");
        assert_eq!(got.skipped, Some(2));
        assert_eq!(got.reasons, [(SkipReason::Unknown, 1), (SkipReason::Conjunct, 1)]);

        let _ = commit(&mut t, 9, &[], 0, SkipCommit::default());
        assert_eq!(t.subst_key(a).unaccounted(), Some(1));
        assert_eq!(t.subst_skips(&ast, a).expect("a record").skipped, Some(1));
        assert_eq!(of(t.subst_text_only(&ast)), [true, false, true]);
        assert_eq!(of(t.subst_certified(&ast)), [false; 3]);
    }

    /// What a certificate leaves out is said only beside a certificate, and
    /// only while the key that was reached has none: a key committed later
    /// decides it.
    #[test]
    fn exempt_reaches_are_counted_while_open() {
        use ExemptReason::{StaticAssert, UnreadMember};

        let ast = ast();
        let mut t = table();
        let arm = entry(&mut t);
        let names = [SkippedName::entry(arm, SkipReason::Conjunct)];
        let one = SkipCommit { names: &names, stops: &[], unrecorded: 0, charged: 1 };
        let open = commit(&mut t, 1, &[], 1, one);
        let clean = commit(&mut t, 2, &[], 0, SkipCommit::default());
        let later = SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: DeclId::new(7),
            args: ArgListId::new(9),
            extra: 0,
        };
        let reached = [
            (t.subst_key(open).delegation(), StaticAssert),
            (t.subst_key(clean).delegation(), StaticAssert),
            (t.subst_key(open).delegation(), UnreadMember),
            (later, UnreadMember),
        ]
        .map(|(target, reason)| ExemptReach { target, reason });
        let a = commit(&mut t, 3, &[], 0, SkipCommit::default());
        let b = commit(&mut t, 4, &[], 1, one);
        for id in [a, b] {
            t.set_subst_exempt(id, &reached);
        }
        let exempt = |t: &WrittenRefs, id| t.subst_exempt(&ast, &t.subst_certified(&ast), id);
        assert_eq!(exempt(&t, a), [(StaticAssert, 1), (UnreadMember, 2)]);
        assert_eq!(exempt(&t, b), []);
        let _ = commit(&mut t, 9, &[], 0, SkipCommit::default());
        assert_eq!(exempt(&t, a), [(StaticAssert, 1), (UnreadMember, 1)]);
        assert_eq!(t.subst_exempt_reaches(a), reached);
    }

    /// A rollback that drops a skipped entry drops its key; the record of a
    /// later key follows it to its new id.
    #[test]
    fn rollback_keeps_records_with_their_keys() {
        let ast = ast();
        let mut t = table();
        let kept_entry = entry(&mut t);
        let m = t.mark(9);
        let lost_entry = entry(&mut t);
        let one = |e, r| [SkippedName { stop: 1, ..SkippedName::entry(e, r) }];
        let stop = |n| [SkipStop { at: Loc::from_raw(n), ordinal: n }];
        let (a, b) =
            (one(lost_entry, SkipReason::Disjunct), one(kept_entry, SkipReason::PackElement));
        let _ = commit(
            &mut t,
            1,
            &[],
            1,
            SkipCommit { names: &a, stops: &stop(3), unrecorded: 0, charged: 1 },
        );
        let _ = commit(
            &mut t,
            2,
            &[],
            1,
            SkipCommit { names: &b, stops: &stop(4), unrecorded: 3, charged: 1 },
        );
        t.truncate(m);
        assert_eq!(t.subst_key_len(), 1);
        let id = SubstKeyId::from_index(0);
        assert_eq!(t.subst_skipped_names(id), b);
        assert_eq!(t.subst_skip_stops(id), stop(4));
        assert_eq!((t.subst_unrecorded(id), t.subst_skip_charge(id)), (3, 1));
        assert!(!t.subst_certified(&ast)[0]);
    }
}
