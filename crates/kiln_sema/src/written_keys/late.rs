//! Late charges (spec/ast.md §18.14.11, WP-5121).
//!
//! An extent conserves a child key into its one bit (rule K): a key that is
//! certified when the extent takes it leaves the bit clear. A committed key
//! can still be charged later in the unit, when a repeat of its identity
//! disagrees with its first run and marks it `diverged` (§18.14.12). A key
//! consumer sees such a late charge through its delegation edge; a bit has
//! no edge, so an extent that conserved the key as certified would keep its
//! bit clear, and every reader of the bit would stay certified while its
//! verdict follows declaration order.
//!
//! So a charge that can still arrive late stays pending until the end of
//! the unit, in a graph of wait edges ([`LateBits`]). A holder (key scope,
//! extent, deduced-default attempt) keeps the edges of what it relied on
//! directly: a certified key its extent conserved or whose base-specifier
//! choice it read (`Key`), or the vertex of a pending bit it read clear
//! (`Vertex`). A holder that closes clear
//! without a key of its own gives the holder below one edge for all of
//! them: an extent publishes its bit as a pending vertex, and any other
//! holder wraps its edges in a vertex. A key holder keeps its edges with
//! its key when it commits; a memoized computation (a satisfaction, a
//! trait-form evaluation, an operand walk) keeps one vertex for its later
//! readers. A vertex never changes once made and names only older
//! vertices, so no list is ever copied along a chain of readers: the work
//! is one edge per read.
//!
//! At the end of the unit ([`Sema::settle_late_charges`]) one pass over
//! the graph, linear in its edges, finds every key that is not certified
//! (on its own, through a delegation, or through a wait) and charges each
//! waiting key that reaches one of them, other than itself, one miss, as an
//! eager reader of a set bit would have been; the others keep their
//! certificates (a wait that never receives a charge costs nothing). The
//! graph is part of `TemplState`: PCH snapshots carry it whole, module
//! images carry the part the pending bits and waiting keys reach, and a
//! PCH prefix does not settle (the unit that includes it does).
//!
//! A holder also keeps an edge to every class whose definition it read
//! (`Class`, WP-5834): a trait, an exception specification, a conversion, an
//! initialization, an overload candidate and a completion read a class whose
//! name no row of the holder has. The settlement turns the edges into two
//! things. The classes become the holder's list of definitions it read
//! ([`WrittenRefs::subst_class_reads`]), which leads a consumer to what their
//! completion looked up. And a holder that read a definition with a miss of
//! its own ([`Sema::class_definition_waits`]) is charged as a reader of any
//! other fact is.

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, Defaulted, DefinitionBits};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{TypeFlags, TypeView};
use kiln_ast::written_refs::{ClassReader, SubstDelegation, SubstKeyId, SubstKind};
use kiln_ast::{ArgListId, DeclId};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::{ChargeTarget, ExtentHolder, KeyScopeId};
use crate::Sema;

/// A bit an extent published clear whose state still waits on a late
/// charge (spec/ast.md §18.14.11, WP-5121).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(crate) enum LateNode {
    /// The entity's declaration-extent bit (`TemplState::extent_miss`,
    /// first declaration).
    Extent(DeclId),
    /// A function's exception-specification bit (`TemplState::exc_spec_miss`).
    ExcSpec(DeclId),
    /// A function's body bit (`TemplState::body_miss`).
    Body(DeclId),
    /// A cached satisfaction's bit (`TemplState::sat_memo_miss`).
    Sat(DeclId, ArgListId),
    /// A class template's selection bit or a specialization's selection
    /// mark (`TemplState::selection_miss`, first declaration; rule S,
    /// WP-5142).
    Selection(DeclId),
}

/// One wait edge of the late-charge graph (spec/ast.md §18.14.11,
/// WP-5121): what its source relied on as certified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(crate) enum LateEdge {
    /// A committed key, by identity: reached by a charge when it is not
    /// certified at the end of the unit.
    Key(SubstDelegation),
    /// A vertex of [`LateBits`]: reached when any of its edges is.
    Vertex(u32),
    /// The definition of a class (first declaration): reached when what the
    /// definition is made of is not accounted for (WP-5834).
    Class(DeclId),
    /// A class that had no definition when it was read: reached when it has
    /// one at the end of the unit (WP-5834).
    Undefined(DeclId),
    /// Measurement: why a class was read.
    Cause(DeclId, u8),
    /// A read that no name in the table stands for: of a class that a module
    /// image has no name for, or of one without a definition that no template
    /// gives one. Always reached (WP-5834).
    Unnamed,
}

/// The late-charge graph (spec/ast.md §18.14.11, WP-5121): the pending
/// bits, the keys that wait on a late charge, and the vertices their
/// edges reach. Carried whole in PCH snapshots; module images carry the
/// part the pending bits (but the satisfaction bits, as the cache) and the
/// waiting keys reach.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub(crate) struct LateBits {
    /// Every vertex's edges, each vertex's contiguous at `spans[v]`
    /// (start, length). A vertex is never changed once made, and its
    /// edges name only older vertices.
    edges: Vec<LateEdge>,
    spans: Vec<(u32, u32)>,
    /// Each pending bit and the vertex its clear state waits on, as of its
    /// latest publication.
    pub(crate) nodes: FxHashMap<LateNode, u32>,
    /// Each committed key (by identity) that relied on a pending bit, and
    /// the edges it waits on (never its own identity directly).
    pub(crate) keys: FxHashMap<SubstDelegation, Vec<LateEdge>>,
}

impl LateBits {
    /// The number of vertices.
    pub(crate) fn vertex_len(&self) -> usize {
        self.spans.len()
    }

    /// The edges of vertex `v`.
    pub(crate) fn vertex(&self, v: u32) -> &[LateEdge] {
        let (start, len) = self.spans[v as usize];
        &self.edges[start as usize..start as usize + len as usize]
    }

    /// Makes a vertex with `edges` (each naming an older vertex); returns
    /// its number.
    pub(crate) fn add_vertex(&mut self, edges: &[LateEdge]) -> u32 {
        let v = self.spans.len() as u32;
        debug_assert!(edges.iter().all(|e| !matches!(*e, LateEdge::Vertex(w) if w >= v)));
        self.spans.push((self.edges.len() as u32, edges.len() as u32));
        self.edges.extend_from_slice(edges);
        v
    }
}

/// Adds edge `e` to a holder's `list` (a repeat of the last one is
/// dropped; the list is sorted and deduplicated when it is wrapped).
#[inline]
pub(crate) fn push_edge(list: &mut Vec<LateEdge>, e: LateEdge) {
    if list.last() != Some(&e) {
        list.push(e);
    }
}

/// `list` sorted and deduplicated. A reader that found a class undefined and
/// then had it defined (a trait asks for the definition after it looked) read
/// the definition.
fn normalized(list: &[LateEdge]) -> Vec<LateEdge> {
    let mut v = list.to_vec();
    v.sort_unstable();
    v.dedup();
    if v.iter().any(|e| matches!(e, LateEdge::Undefined(_))) {
        let all = v.clone();
        let read = |d| all.binary_search(&LateEdge::Class(d)).is_ok();
        v.retain(|e| !matches!(*e, LateEdge::Undefined(d) if read(d)));
    }
    v
}

/// What a queued late read reads.
#[derive(Clone, Copy, Debug)]
pub(super) enum LateSource {
    /// A pending bit, as of the drain.
    Node(LateNode),
    /// An edge a memo replays.
    Edge(LateEdge),
}

/// A read of a pending bit queued with the holder it charges at the read
/// ([`Sema::late_read`]), applied by [`Sema::drain_late_reads`] before
/// that holder closes, as a base-choice read is.
#[derive(Clone, Copy, Debug)]
pub(super) struct LateRead {
    pub(super) source: LateSource,
    pub(super) target: ChargeTarget,
}

impl Sema<'_, '_> {
    /// Whether waits are recorded now: keys on, and not a shadow replay
    /// or an image build, which commit nothing.
    pub(super) fn late_recording(&self) -> bool {
        self.records_written_refs()
            && self.ast.written_refs.subst_keys_on()
            && self.key_scopes.shadow_alias_replays == 0
            && self.key_scopes.image_builds == 0
    }

    /// Whether bit `n` is pending (published clear with a wait).
    #[inline]
    pub(crate) fn late_pending(&self, n: LateNode) -> bool {
        let nodes = &self.templ.late.nodes;
        !nodes.is_empty() && nodes.contains_key(&n)
    }

    /// The edge to pending bit `n`'s vertex, when waits are recorded.
    pub(super) fn late_node_edge(&self, n: LateNode) -> Option<LateEdge> {
        let nodes = &self.templ.late.nodes;
        if nodes.is_empty() || !self.late_recording() {
            return None;
        }
        nodes.get(&n).map(|&v| LateEdge::Vertex(v))
    }

    /// Whether no extent bit is set and none is pending: a reader of the
    /// extent bits has nothing to read.
    #[inline]
    pub(crate) fn no_extent_bits(&self) -> bool {
        self.templ.extent_miss.is_empty() && self.templ.late.nodes.is_empty()
    }

    /// A reader found bit `n` clear where a set bit would charge the
    /// innermost holder: when it is pending, that holder (and the
    /// recording `Deduction` scopes the holder walk passes, as for a
    /// charge) takes an edge to its vertex. Queued, as base-choice reads
    /// are, because most bit reads take `&self`.
    pub(crate) fn late_read(&self, n: LateNode) {
        if self.late_pending(n) {
            self.late_queue(LateSource::Node(n));
        }
    }

    /// [`Self::late_read`] of an edge a memo kept for its readers.
    pub(crate) fn note_cause(&self, q: kiln_ast::QualType, why: u8) {
        if kiln_ast::written_refs::trial_mode() != 2
            || self.key_scopes.reads_muted.get() != 0
            || !self.late_recording()
            || self.no_extent_holder_open()
        {
            return;
        }
        if let Some(d) = self.ast.types.as_record(self.non_reference(q)) {
            self.late_read_edge(LateEdge::Cause(self.ast.first(d), why));
        }
    }

    pub(crate) fn dtor_probe(&self, d: DeclId) {
        self.note_cause(self.class_type(d), 2);
    }

    pub(crate) fn late_read_edge(&self, e: LateEdge) {
        self.late_queue(LateSource::Edge(e));
    }

    /// Tells the audit that a read of class `first` passed the gate, for each
    /// holder that gets its edge ([`Self::late_queue`]). A read whose edge is
    /// dropped passed no gate, and one whose edge goes to another holder than
    /// the one the audit logs the lookup for did not for that one.
    #[cfg(debug_assertions)]
    pub(crate) fn audit_gate(&self, first: DeclId) {
        use kiln_ast::trait_read_audit::{Holder, note_gate};
        let ks = &self.key_scopes;
        let (holder, tees) = self.extent_holder_tees_in(false);
        let key = |id: KeyScopeId| ks.scopes.get(id.0 as usize).map(|s| Holder::Key(s.serial));
        let to = match holder {
            ExtentHolder::Key(id) => key(id),
            ExtentHolder::Extent => ks.extents.last().map(|e| Holder::Extent(e.serial)),
            ExtentHolder::Attempt => {
                note_gate(first, None);
                None
            }
            _ => None,
        };
        for h in to.into_iter().chain(tees.into_iter().filter_map(key)) {
            note_gate(first, Some(h));
        }
    }

    fn late_queue(&self, source: LateSource) {
        if self.key_scopes.reads_muted.get() != 0 || !self.late_recording() {
            return;
        }
        // What an evaluation asks sema for (a reflection query, an exception
        // specification) is part of the value the holder around it reads.
        let bit = matches!(source, LateSource::Node(_));
        let (holder, tees) = self.extent_holder_tees_in(bit);
        let mut q = self.key_scopes.late_reads.borrow_mut();
        if matches!(holder, ExtentHolder::Key(_) | ExtentHolder::Extent | ExtentHolder::Attempt) {
            q.push(LateRead { source, target: self.charge_target_for(holder) });
        }
        for t in tees {
            q.push(LateRead { source, target: self.charge_target_for(ExtentHolder::Key(t)) });
        }
    }

    /// Whether entity `d`'s declaration-extent bit (`d` a first
    /// declaration) is set; a clear pending one is read
    /// ([`Self::late_read`]).
    #[inline]
    pub(crate) fn extent_bit(&self, d: DeclId) -> bool {
        let set = self.templ.extent_miss.contains(&d);
        if !set {
            self.late_read(LateNode::Extent(d));
        }
        set
    }

    /// Rule S (spec/ast.md §18.14.11, WP-5142): whether selection fact `d`
    /// (a class template's bit or a specialization's mark, `d` a first
    /// declaration) is set; with `late`, a clear pending one is read
    /// ([`Self::late_read`]).
    #[inline]
    pub(crate) fn selection_fact(&self, d: DeclId, late: bool) -> bool {
        let set = self.templ.selection_miss.contains(&d);
        if !set && late {
            self.late_read(LateNode::Selection(d));
        }
        set
    }

    /// Whether no body bit is set and none is pending: a reader of the
    /// body bits has nothing to read.
    #[inline]
    pub(crate) fn no_body_bits(&self) -> bool {
        self.templ.body_miss.is_empty() && !self.late_body_pending()
    }

    /// Whether some body bit is pending: scanned once, then kept by
    /// [`Self::note_late_node`] at every new pending bit, so a unit with
    /// pending bits of other kinds only reads the body bits it has.
    pub(super) fn late_body_pending(&self) -> bool {
        let nodes = &self.templ.late.nodes;
        if nodes.is_empty() {
            return false;
        }
        match self.key_scopes.late_body.get() {
            0 => {
                let any = nodes.keys().any(|n| matches!(n, LateNode::Body(_)));
                self.key_scopes.late_body.set(if any { 2 } else { 1 });
                any
            }
            state => state == 2,
        }
    }

    /// Bit `n` became pending (published, or carried in by a module image).
    pub(crate) fn note_late_node(&self, n: LateNode) {
        if matches!(n, LateNode::Body(_)) {
            self.key_scopes.late_body.set(2);
        }
    }

    /// Whether function `f`'s body bit (`f` a first declaration) is set;
    /// a clear pending one is read ([`Self::late_read`]). Every reader of
    /// a body bit that charges the innermost holder goes through here
    /// (spec/ast.md §18.14.11, WP-5131); a `ConstexprBody` key scope,
    /// charged directly, takes the edge itself
    /// ([`Sema::close_constexpr_body_scope`]).
    #[inline]
    pub(crate) fn body_bit(&self, f: DeclId) -> bool {
        let set = !self.templ.body_miss.is_empty() && self.templ.body_miss.contains(&f);
        if !set {
            self.late_read(LateNode::Body(f));
        }
        set
    }

    /// Whether no selection fact is set and no bit is pending: a reader of
    /// the selection facts has nothing to read.
    #[inline]
    pub(crate) fn no_selection_facts(&self) -> bool {
        self.templ.selection_miss.is_empty() && self.templ.late.nodes.is_empty()
    }

    /// [`Self::extent_bit`] for a key scope `s` charged directly (not
    /// through the holder walk): it takes the edge itself.
    pub(super) fn extent_bit_for(&self, s: &mut super::KeyScope, d: DeclId) -> bool {
        let set = self.templ.extent_miss.contains(&d);
        if !set && let Some(e) = self.late_node_edge(LateNode::Extent(d)) {
            push_edge(&mut s.late, e);
        }
        set
    }

    /// Applies the queued late reads to their holders that are still
    /// open (called with the base-choice reads, before a holder closes).
    pub(super) fn drain_late_reads(&mut self) {
        if self.key_scopes.late_reads.get_mut().is_empty() {
            return;
        }
        let mut reads = std::mem::take(self.key_scopes.late_reads.get_mut());
        for r in reads.drain(..) {
            let edge = match r.source {
                LateSource::Node(n) => self.templ.late.nodes.get(&n).map(|&v| LateEdge::Vertex(v)),
                LateSource::Edge(e) => Some(e),
            };
            if let Some(e) = edge {
                self.late_apply(r.target, e);
            }
        }
        let q = self.key_scopes.late_reads.get_mut();
        if q.is_empty() {
            *q = reads;
        }
    }

    /// Holder `target` (if still open) takes edge `e`; an open memo
    /// journal keeps it too.
    fn late_apply(&mut self, target: ChargeTarget, e: LateEdge) {
        if target.suppressed {
            return;
        }
        let ks = &mut self.key_scopes;
        let list = match target.holder {
            ExtentHolder::Key(id) => ks
                .scopes
                .get_mut(id.0 as usize)
                .filter(|s| s.serial == target.serial)
                .map(|s| &mut s.late),
            ExtentHolder::Extent => ks
                .extents
                .get_mut(target.index)
                .filter(|x| x.serial == target.serial && !x.missed)
                .map(|x| &mut x.late),
            ExtentHolder::Attempt => ks
                .deduced_default_attempts
                .get_mut(target.index)
                .filter(|a| a.serial == target.serial)
                .map(|a| if target.in_default { &mut a.late_default } else { &mut a.late }),
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => None,
        };
        if let Some(list) = list {
            push_edge(list, e);
            if ks.late_journal_depth != 0 {
                ks.late_journal.push(e);
            }
            self.ast.written_refs.note_subst_late_work(1);
        }
    }

    /// One edge for all of `list`: none for an empty list, its one edge,
    /// else a new vertex with its edges.
    pub(super) fn late_wrap(&mut self, list: &[LateEdge]) -> Option<LateEdge> {
        match list {
            [] => None,
            [e] => Some(*e),
            _ => {
                let edges = normalized(list);
                if let [e] = edges[..] {
                    return Some(e);
                }
                self.ast.written_refs.note_subst_late_work(edges.len());
                Some(LateEdge::Vertex(self.templ.late.add_vertex(&edges)))
            }
        }
    }

    /// Combines an optional late-wait edge with an additional edge into one
    /// edge (for memos that merge journaled waits with delegated-key waits).
    pub(crate) fn merge_late_edges(
        &mut self,
        a: Option<LateEdge>,
        b: LateEdge,
    ) -> Option<LateEdge> {
        match a {
            None => Some(b),
            Some(a) if a == b => Some(a),
            Some(a) => self.late_wrap(&[a, b]),
        }
    }

    /// The vertex for all of `list` (none for an empty list).
    pub(super) fn late_vertex(&mut self, list: &[LateEdge]) -> Option<u32> {
        match self.late_wrap(list)? {
            LateEdge::Vertex(v) => Some(v),
            e => {
                self.ast.written_refs.note_subst_late_work(1);
                Some(self.templ.late.add_vertex(&[e]))
            }
        }
    }

    /// The innermost holder (and the recording `Deduction` scopes the walk
    /// passes, but `skip`) takes edge `e`: what a holder that closed clear,
    /// observed by the holder below, waited on.
    pub(super) fn late_inherit(&mut self, e: LateEdge, skip: Option<KeyScopeId>) {
        if !self.late_recording() {
            return;
        }
        let (mut holder, mut tees) = self.extent_holder_tees_in(false);
        if let Some(id) = skip {
            tees.retain(|&t| t != id);
            if holder == ExtentHolder::Key(id) {
                holder = ExtentHolder::None;
            }
        }
        let target = self.charge_target_for(holder);
        self.late_apply(target, e);
        for t in tees {
            let target = self.charge_target_for(ExtentHolder::Key(t));
            self.late_apply(target, e);
        }
    }

    /// [`Self::late_inherit`] of one edge for all of `list`.
    pub(super) fn late_inherit_list(&mut self, list: &[LateEdge], skip: Option<KeyScopeId>) {
        if list.is_empty() || !self.late_recording() {
            return;
        }
        if let Some(e) = self.late_wrap(list) {
            self.late_inherit(e, skip);
        }
    }

    /// Rule K for certified child key `k` under extent holder `target`:
    /// the extent's clear bit waits on it. Returns whether the wait is
    /// kept.
    pub(super) fn late_conserve(&mut self, target: ChargeTarget, k: SubstKeyId) -> bool {
        if !self.late_recording() {
            return false;
        }
        let identity = self.ast.written_refs.subst_key(k).delegation();
        self.late_apply(target, LateEdge::Key(identity));
        true
    }

    /// An extent ended with its bit `n` clear while it waited on `list`:
    /// the bit is pending on one vertex for them. Returns that vertex.
    pub(super) fn late_publish(&mut self, n: LateNode, list: &[LateEdge]) -> Option<u32> {
        if list.is_empty() || !self.late_recording() {
            return None;
        }
        let v = self.late_vertex(list)?;
        self.late_publish_vertex(n, v);
        Some(v)
    }

    /// Bit `n` is pending on vertex `v`. Republished (an entity whose
    /// extent runs again) it waits on both runs' vertices; a reader that
    /// read it before keeps the vertex it read.
    pub(super) fn late_publish_vertex(&mut self, n: LateNode, v: u32) {
        if !self.late_recording() {
            return;
        }
        let Some(&old) = self.templ.late.nodes.get(&n) else {
            let _ = self.templ.late.nodes.insert(n, v);
            self.note_late_node(n);
            // Nothing read the bit before its extent ended; a class walked
            // `Clean` meanwhile (none should be) is walked again.
            if let LateNode::Extent(d) = n
                && self.has_clean_operand_walk(d)
            {
                self.drop_clean_operand_walks();
            }
            return;
        };
        let late = &self.templ.late;
        let (before, now) = (late.vertex(old), late.vertex(v));
        if old == v || (before.len() <= 16 && now.iter().all(|e| before.contains(e))) {
            return;
        }
        let mut both = [LateEdge::Vertex(old), LateEdge::Vertex(v)];
        both.sort_unstable();
        let u = self.templ.late.add_vertex(&both);
        self.ast.written_refs.note_subst_late_work(2);
        let _ = self.templ.late.nodes.insert(n, u);
        // A republished bit gained waits that an earlier reader's memoized
        // trait-form re-evaluation, or an operand walk that kept the older
        // vertex, lacks.
        self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        self.drop_late_operand_walks();
    }

    /// A memoized answer's bit `n` (a cached satisfaction's) is pending on
    /// edge `e`, or no longer pending when the answer is computed again
    /// with no wait.
    pub(crate) fn late_memo_node(&mut self, n: LateNode, e: Option<LateEdge>) {
        match e.and_then(|e| self.late_vertex(&[e])) {
            Some(v) => {
                let _ = self.templ.late.nodes.insert(n, v);
            }
            None => {
                if !self.templ.late.nodes.is_empty() {
                    let _ = self.templ.late.nodes.remove(&n);
                }
            }
        }
    }

    /// A key scope closed with edges `list`: they are its key's when it
    /// committed or reused one (`key`), else the holder below's.
    pub(super) fn late_close_scope(&mut self, key: Option<SubstKeyId>, list: &[LateEdge]) {
        if list.is_empty() || !self.late_recording() {
            return;
        }
        match key {
            Some(k) => {
                let identity = self.ast.written_refs.subst_key(k).delegation();
                let own = LateEdge::Key(identity);
                if list.iter().all(|&e| e == own) {
                    return;
                }
                let entry = self.templ.late.keys.entry(identity).or_default();
                for e in normalized(list) {
                    if e != own {
                        push_edge(entry, e);
                    }
                }
                self.ast.written_refs.note_subst_late_work(list.len());
            }
            None => self.late_inherit_list(list, None),
        }
    }

    /// A deduced-default attempt of caller scope `caller` (with `serial`)
    /// ended: the caller takes the signature's edges, and the default's
    /// when the deduction was `accepted` (as for its misses), one edge
    /// each.
    pub(super) fn late_close_attempt(
        &mut self,
        caller: KeyScopeId,
        serial: u32,
        accepted: bool,
        late: &[LateEdge],
        late_default: &[LateEdge],
    ) {
        let sig = self.late_wrap(late);
        let default = if accepted { self.late_wrap(late_default) } else { None };
        if let Some(s) = self.key_scopes.scopes.get_mut(caller.0 as usize)
            && s.serial == serial
        {
            for e in [sig, default].into_iter().flatten() {
                push_edge(&mut s.late, e);
                self.ast.written_refs.note_subst_late_work(1);
            }
        }
    }

    /// Opens the journal of a memoized computation (rule O): every edge
    /// some holder takes while it runs is the memo's too.
    pub(super) fn late_journal_begin(&mut self) -> usize {
        self.key_scopes.late_journal_depth += 1;
        self.key_scopes.late_journal.len()
    }

    /// Ends [`Self::late_journal_begin`]: one edge for the edges taken
    /// since `mark`. An enclosing journal keeps that one edge in their
    /// place.
    pub(super) fn late_journal_end(&mut self, mark: usize) -> Option<LateEdge> {
        let ks = &mut self.key_scopes;
        ks.late_journal_depth = ks.late_journal_depth.saturating_sub(1);
        let taken: Vec<LateEdge> =
            ks.late_journal.drain(mark.min(ks.late_journal.len())..).collect();
        let e = self.late_wrap(&taken);
        let ks = &mut self.key_scopes;
        if ks.late_journal_depth == 0 {
            ks.late_journal.clear();
        } else if let Some(e) = e {
            ks.late_journal.push(e);
        }
        e
    }

    /// The innermost holder read the definition of class `d` (spec/ast.md
    /// §18.14.11, WP-5834): it keeps an edge to it. Which classes need a
    /// record is decided at the end of the unit
    /// ([`WrittenRefs::class_needs_record`]). `requested`: the read is the
    /// request that defines it. One made while the class is instantiated
    /// comes before the definition; any other one has tried, so a class
    /// without a definition stays undefined for this reader. That counts for
    /// a class that no template defines, whether or not the unit defines it
    /// later: nothing here says where its definition is, and a template can
    /// choose it (`struct GMO::N {};`).
    pub(super) fn late_class_read(&self, d: DeclId, requested: bool) {
        if self.kind_of(d) != DeclKind::CXXRecord {
            return;
        }
        let first = self.ast.first(d);
        if self.key_scopes.reads_muted.get() != 0 {
            return;
        }
        #[cfg(debug_assertions)]
        self.audit_gate(first);
        if !self.late_recording() || self.no_extent_holder_open() {
            return;
        }
        let Some(def) = self.ast.definition_unaudited(first) else {
            let being_made = || self.key_scopes.extents.iter().any(|e| e.entity == first);
            // The definition of a closure type is where its expression is.
            if requested && being_made() || self.ast.closure_lambda(first).is_some() {
                self.late_read_edge(LateEdge::Class(first));
                return;
            }
            self.late_read_edge(LateEdge::Undefined(first));
            if !self.is_implicit_specialization(first) {
                self.late_read_edge(LateEdge::Unnamed);
            }
            return;
        };
        if self.ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) {
            return;
        }
        // The holder is the class's own extent: nothing else reads it here.
        if self.key_scopes.extents.last().is_some_and(|e| e.entity == first)
            && self.extent_holder_tees_in(false).0 == ExtentHolder::Extent
        {
            return;
        }
        self.late_read_edge(LateEdge::Class(first));
    }

    /// Whether a template defines class `d` when it is needed: an implicit
    /// specialization of a class template, or a member class of one.
    fn is_implicit_specialization(&self, d: DeclId) -> bool {
        match self.ast.spec_info(d) {
            Some((_, s)) => s.kind != SpecKind::ExplicitSpecialization,
            None => self.ast.instantiated_from(d).is_some(),
        }
    }

    /// What the definition of class `c` (a first declaration) relies on, as
    /// edges, and whether it has a miss of its own (WP-5834): its extent's
    /// bit, what selected the definition (rule S and the matches against the
    /// partial specializations), its base clause, and the definitions of its
    /// bases and of the classes of its fields.
    fn class_definition_waits(&mut self, c: DeclId) -> (bool, Vec<LateEdge>) {
        let mut waits = Vec::new();
        if self.templ.extent_miss.contains(&c) || self.completion_selection_missed(c, false) {
            return (true, waits);
        }
        let ast = &self.ast;
        // A completion that failed: the request linked what it selected.
        let Some(def) = ast.definition_unaudited(c) else { return (false, waits) };
        if ast.decls.get(def).has(DeclFlags::INVALID)
            || !ast.decls.record(def).is_some_and(|x| x.defn.contains(DefinitionBits::COMPLETE))
        {
            return (true, waits);
        }
        if self.has_open_member(def) {
            return (true, waits);
        }
        let mut node = |n: LateNode| {
            waits.extend(self.templ.late.nodes.get(&n).map(|&v| LateEdge::Vertex(v)));
        };
        node(LateNode::Extent(c));
        for d in self.completion_selection_facts(c) {
            node(LateNode::Selection(d));
        }
        let mut subobject = |q| waits.extend(self.subobject_class(q).map(LateEdge::Class));
        for b in ast.decls.bases(def, &ast.lists) {
            subobject(ast.types.canonical(b.ty));
        }
        for m in ast.members(def) {
            if ast.decls.get(m).kind() == DeclKind::Field
                && let Some(t) = ast.decls.get(m).ty()
            {
                subobject(ast.types.canonical(t));
            }
        }
        if let Some((template, args)) = self.base_clause_key_identity(c) {
            waits.push(LateEdge::Key(SubstDelegation {
                kind: SubstKind::BaseClause,
                template,
                args,
                extra: 0,
            }));
        }
        self.ensure_spec_partial_keys_cached(c);
        for &k in self.key_scopes.spec_partial_keys.get(&c).into_iter().flatten() {
            waits.push(LateEdge::Key(self.ast.written_refs.subst_key(k).delegation()));
        }
        (false, normalized(&waits))
    }

    /// Whether class `def`, written outside templates, has a member that a
    /// constant expression or a type can ask for what this unit does not
    /// give: the value of a constant static data member, the bound of an
    /// array, the body of a `constexpr` function, a return type to deduce. A
    /// definition can give it through a name that a template chooses
    /// (`constexpr int GMO::s = 1;`), and where the choice is another class
    /// nothing here says so (WP-5143). A member template is counted where a
    /// check can call it (`closed::has_member_template` of `kiln_ast`).
    fn has_open_member(&self, def: DeclId) -> bool {
        let ast = &self.ast;
        let closure = ast.closure_lambda(def).is_some();
        if closure || ast.spec_info(def).is_some() || ast.instantiated_from(def).is_some() {
            return false;
        }
        ast.own_members(def).any(|m| {
            let Some(ty) = ast.decls.get(m).ty() else { return false };
            if let Some(f) = ast.decls.function(m) {
                let deduced = ast
                    .types
                    .proto(ty)
                    .is_some_and(|p| ast.types.flags(p.ret().ty()).contains(TypeFlags::UNDEDUCED));
                return (deduced || f.spec.constexpr_kind() != ConstexprKind::None)
                    && f.spec.defaulted() == Defaulted::No
                    && ast.definition(m).is_none();
            }
            let unbound = matches!(
                ast.types.view(ast.types.canonical(ty).ty()),
                TypeView::IncompleteArray(_)
            );
            ast.decls.var(m).is_some_and(|v| v.init.is_none())
                && (unbound || ast.types.effective_quals(ty).is_const())
                && ast.redecls_of(m).nth(1).is_none()
        })
    }

    /// The end of the unit (spec/ast.md §18.14.11, WP-5121): every
    /// waiting key that reaches, through its edges, the vertices and the
    /// class definitions they name, a key other than itself that is not
    /// certified (on its own account, a late charge such as a `diverged`
    /// repeat above all, through its delegations, or through its own wait)
    /// or a class definition with a miss of its own (WP-5834) is charged one
    /// miss, as an eager reader of a set bit is, when it counts none yet. One pass, linear in the
    /// keys, their delegations and the graph's edges: the keys that are
    /// not certified are found by one propagation over the reliance graph
    /// with the wait edges added, every vertex and class then learns up to
    /// two of them it reaches, and a waiting key is charged when one of its
    /// edges reaches one that is not itself. A cycle alone charges nothing.
    /// A key charged leaves the waiting set; the rest stays (a module image
    /// carries it to the importer, whose own end of unit settles again). Not
    /// at the end of a PCH prefix: the unit that includes it settles.
    pub fn settle_late_charges(&mut self) {
        if self.tu_prefix || !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let classes = self.late_classes();
        self.list_class_reads();
        if self.templ.late.keys.is_empty() {
            return;
        }
        let refs = &self.ast.written_refs;
        let late = &self.templ.late;
        let n = refs.subst_key_len();
        let nv = late.vertex_len();
        let nc = classes.list.len();
        // The graph's slots: the committed keys, the vertices, the classes,
        // and one for a class without a name.
        let unnamed = n + nv + nc;
        let slot = |e: &LateEdge| match *e {
            LateEdge::Key(d) => refs.subst_delegation_key(d).map(SubstKeyId::index),
            LateEdge::Vertex(v) => Some(n + v as usize),
            LateEdge::Class(d) => classes.slot.get(&d).map(|&c| n + nv + c as usize),
            LateEdge::Undefined(d) => classes.defined_late.contains(&d).then_some(unnamed),
            LateEdge::Unnamed => Some(unnamed),
            LateEdge::Cause(..) => None,
        };
        let mut relied_by: Vec<Vec<u32>> = vec![Vec::new(); unnamed + 1];
        let mut steps = 0usize;
        let own = refs.subst_reliance(&self.ast, |r, t| relied_by[t].push(r as u32));
        let vertices = (0..nv).map(|v| (n + v, late.vertex(v as u32)));
        let definitions = classes.waits.iter().enumerate().map(|(c, w)| (n + nv + c, &w[..]));
        for (from, edges) in vertices.chain(definitions) {
            for e in edges {
                if let Some(t) = slot(e) {
                    relied_by[t].push(from as u32);
                    steps += 1;
                }
            }
        }
        let mut waiting: Vec<(SubstDelegation, SubstKeyId)> =
            late.keys.keys().filter_map(|&d| Some((d, refs.subst_delegation_key(d)?))).collect();
        waiting.sort_unstable();
        for &(d, id) in &waiting {
            let k = id.index();
            for e in &late.keys[&d] {
                if let Some(t) = slot(e)
                    && t != k
                {
                    relied_by[t].push(k as u32);
                    steps += 1;
                }
            }
        }
        // Not certified: reached from a key that fails its own verdict, or
        // from a class definition with a miss.
        let mut open = vec![false; unnamed + 1];
        let mut work: Vec<usize> = (0..n).filter(|&i| !own[i]).collect();
        work.extend(classes.missed.iter().map(|&c| n + nv + c as usize));
        work.push(unnamed);
        for &i in &work {
            open[i] = true;
        }
        while let Some(t) = work.pop() {
            for &r in &relied_by[t] {
                let r = r as usize;
                steps += 1;
                if !open[r] {
                    open[r] = true;
                    work.push(r);
                }
            }
        }
        let missed = classes.missed.iter().map(|&c| n + nv + c as usize);
        let reach = late_reach(n, &relied_by, &open, missed.chain([unnamed]), &mut steps);
        // The open slots that are a class or a vertex that names an open one.
        let mut by_class = vec![false; unnamed + 1];
        let mut work: Vec<usize> = (n + nv..=unnamed).filter(|&t| open[t]).collect();
        while let Some(t) = work.pop() {
            if std::mem::replace(&mut by_class[t], true) {
                continue;
            }
            let vertices = n as u32..(n + nv) as u32;
            work.extend(relied_by[t].iter().filter(|r| vertices.contains(r)).map(|&r| r as usize));
        }
        drop(relied_by);
        // Each charged key, and whether a class definition is a reason.
        let mut charged: Vec<(SubstDelegation, SubstKeyId, bool)> = Vec::new();
        for (d, id) in waiting {
            let k = id.index();
            if !open[k] {
                continue;
            }
            let mut reaches = late.keys[&d].iter().filter_map(slot).filter(|&t| {
                if t < n {
                    t != k && open[t]
                } else {
                    reach[t - n].iter().any(|&w| w != NONE && w as usize != k)
                }
            });
            if let Some(first) = reaches.next() {
                charged.push((d, id, by_class[first] || reaches.any(|t| by_class[t])));
            }
        }
        steps += charged.len();
        for (d, id, in_class) in charged {
            let _ = self.templ.late.keys.remove(&d);
            let refs = &mut self.ast.written_refs;
            // A key with a miss of its own is not charged once more; the word
            // goes with it all the same.
            let counted = refs.subst_key(id).unaccounted().is_some_and(|n| n > 0);
            if (counted || refs.charge_subst_late(id)) && in_class {
                refs.note_missed_in_class(id);
            }
        }
        self.ast.written_refs.note_subst_late_work(steps);
    }

    /// The class definitions the graph's edges reach, and what each relies
    /// on (WP-5834).
    fn late_classes(&mut self) -> LateClasses {
        let mut out = LateClasses::default();
        let mut undefined: Vec<DeclId> = Vec::new();
        let mut found = |e: &LateEdge, out: &mut LateClasses| match *e {
            LateEdge::Class(d) => out.add(d),
            LateEdge::Undefined(d) => undefined.push(d),
            LateEdge::Key(_) | LateEdge::Vertex(_) | LateEdge::Unnamed | LateEdge::Cause(..) => {}
        };
        let late = &self.templ.late;
        late.edges.iter().for_each(|e| found(e, &mut out));
        late.keys.values().flatten().for_each(|e| found(e, &mut out));
        out.defined_late =
            undefined.into_iter().filter(|&d| self.ast.definition_unaudited(d).is_some()).collect();
        // What a definition is made of joins the list while it is walked.
        out.list.sort_unstable();
        out.slot = out.list.iter().zip(0..).map(|(&d, i)| (d, i)).collect();
        let mut i = 0;
        while let Some(&c) = out.list.get(i) {
            let closed = !self.ast.written_refs.class_needs_record(&self.ast, c);
            let (missed, waits) =
                if closed { (false, Vec::new()) } else { self.class_definition_waits(c) };
            if missed {
                out.missed.push(i as u32);
            }
            for e in &waits {
                if let LateEdge::Class(d) = *e {
                    out.add(d);
                }
            }
            self.ast.written_refs.note_subst_late_work(1 + waits.len());
            out.waits.push(waits);
            i += 1;
        }
        out
    }

    /// Gives the table the definitions each key and each entity read
    /// ([`WrittenRefs::subst_class_reads`], WP-5834): the classes its edges
    /// name, directly or in what a computation without a key of its own
    /// handed it, without those that the reader names itself
    /// ([`Self::drop_named_classes`]). An entity's own fact ends the walk: its
    /// reader has the entity, whose list has the rest.
    fn list_class_reads(&mut self) {
        let late = &self.templ.late;
        let mut lists: Vec<(ClassReader, Vec<DeclId>)> = Vec::new();
        // A satisfaction and a selection have no list of their own, and
        // nothing that a reader has names the variable of a template-id.
        let listed = |n: &LateNode| match *n {
            LateNode::Extent(d) => {
                self.kind_of(d) != DeclKind::Var || self.ast.spec_info(d).is_none()
            }
            LateNode::ExcSpec(_) | LateNode::Body(_) => true,
            LateNode::Sat(..) | LateNode::Selection(_) => false,
        };
        let facts: FxHashSet<u32> =
            late.nodes.iter().filter(|(n, _)| listed(n)).map(|(_, &v)| v).collect();
        let causes = std::cell::RefCell::new(Vec::new());
        let through = matches!(kiln_ast::written_refs::trial_mode(), 4 | 5);
        let mut fact_of: FxHashMap<u32, Vec<DeclId>> = FxHashMap::default();
        if through {
            for (n, &v) in late.nodes.iter().filter(|(n, _)| listed(n)) {
                if let LateNode::Extent(d) | LateNode::ExcSpec(d) | LateNode::Body(d) = *n {
                    fact_of.entry(v).or_default().push(d);
                }
            }
        }
        let index = if through { self.trial_index() } else { FxHashMap::default() };
        let read = |reader: ClassReader, edges: &[LateEdge]| {
            let mut out: Vec<DeclId> = Vec::new();
            let mut seen: FxHashSet<u32> = FxHashSet::default();
            let mut matched: FxHashSet<SubstDelegation> = FxHashSet::default();
            let mut work: Vec<LateEdge> = edges.to_vec();
            let mut names: Option<FxHashSet<DeclId>> = None;
            while let Some(e) = work.pop() {
                match e {
                    LateEdge::Vertex(v) if !facts.contains(&v) && seen.insert(v) => {
                        work.extend_from_slice(late.vertex(v));
                    }
                    LateEdge::Vertex(v) if through && facts.contains(&v) && !seen.contains(&v) => {
                        let names = names.get_or_insert_with(|| self.trial_names(reader, &index));
                        let of = fact_of.get(&v).map_or(&[][..], Vec::as_slice);
                        if !of.iter().any(|&d| self.trial_named(d, names, &out)) {
                            let _ = seen.insert(v);
                            work.extend_from_slice(late.vertex(v));
                        }
                    }
                    // What selected a variable's initializer.
                    LateEdge::Key(d) if d.kind == SubstKind::PartialMatch && matched.insert(d) => {
                        work.extend(late.keys.get(&d).into_iter().flatten());
                    }
                    LateEdge::Class(d) | LateEdge::Undefined(d) => out.push(d),
                    LateEdge::Cause(d, w) => causes.borrow_mut().push((reader, d, w)),
                    _ => {}
                }
            }
            out
        };
        let mut selected: FxHashMap<ClassReader, Vec<DeclId>> = FxHashMap::default();
        for (&d, edges) in &late.keys {
            if let Some(k) = self.ast.written_refs.subst_delegation_key(d) {
                let reads = read(ClassReader::Key(k), edges);
                // The match that selected a specialization's pattern is part
                // of what the specialization is.
                if d.kind == SubstKind::PartialMatch
                    && let Some((_, partial)) = self.ast.partial_spec_info(d.template)
                    && let Some(spec) =
                        self.ast.templates.find_spec(self.ast.first(partial.template), d.args)
                {
                    let spec = ClassReader::Declaration(self.ast.first(spec));
                    selected.entry(spec).or_default().extend_from_slice(&reads);
                }
                lists.push((ClassReader::Key(k), reads));
            }
        }
        for (&node, &v) in &late.nodes {
            let reader = match node {
                LateNode::Extent(d) => ClassReader::Declaration(d),
                LateNode::ExcSpec(d) => ClassReader::ExceptionSpec(d),
                LateNode::Body(d) => ClassReader::Body(d),
                LateNode::Sat(..) | LateNode::Selection(_) => continue,
            };
            let mut reads = read(reader, late.vertex(v));
            reads.extend(selected.remove(&reader).unwrap_or_default());
            lists.push((reader, reads));
        }
        lists.extend(selected);
        for (reader, reads) in &mut lists {
            reads.sort_unstable();
            reads.dedup();
            // A class does not have itself in its list.
            if let ClassReader::Declaration(d) = *reader {
                reads.retain(|&c| c != d);
            }
        }
        self.drop_named_classes(&mut lists);
        lists.retain(|l| !l.1.is_empty());
        self.ast.written_refs.set_class_reads(lists);
        self.ast.written_refs.set_class_causes(causes.into_inner());
    }
}

/// The class definitions a settlement reaches (WP-5834).
#[derive(Default)]
struct LateClasses {
    list: Vec<DeclId>,
    /// Each one's index in `list`.
    slot: FxHashMap<DeclId, u32>,
    /// What each definition relies on.
    waits: Vec<Vec<LateEdge>>,
    /// The definitions with a miss of their own, by index.
    missed: Vec<u32>,
    /// The classes read without a definition that have one now.
    defined_late: FxHashSet<DeclId>,
}

impl LateClasses {
    fn add(&mut self, d: DeclId) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.slot.entry(d) {
            let _ = e.insert(self.list.len() as u32);
            self.list.push(d);
        }
    }
}

/// No source, in a [`late_reach`] slot.
const NONE: u32 = u32::MAX;

/// For each slot past the `n` keys (a vertex or a class), up to two distinct
/// reasons to charge a waiting key that it reaches through slots of its kind
/// alone: a key that is not certified (`open`), or a slot of `missed`. Each
/// slot takes at most two, so the work is linear in `relied_by`. Counts its
/// steps.
fn late_reach(
    n: usize,
    relied_by: &[Vec<u32>],
    open: &[bool],
    missed: impl Iterator<Item = usize>,
    steps: &mut usize,
) -> Vec<[u32; 2]> {
    let mut reach = vec![[NONE; 2]; relied_by.len() - n];
    let mut work: Vec<(usize, u32)> = Vec::new();
    for s in missed {
        reach[s - n][0] = s as u32;
        work.push((s, s as u32));
    }
    work.extend((0..n).filter(|&k| open[k]).map(|k| (k, k as u32)));
    while let Some((t, source)) = work.pop() {
        for &r in &relied_by[t] {
            *steps += 1;
            let r = r as usize;
            if r < n {
                continue;
            }
            let have = &mut reach[r - n];
            if have.contains(&source) {
                continue;
            }
            if let Some(free) = have.iter_mut().find(|w| **w == NONE) {
                *free = source;
                work.push((r, source));
            }
        }
    }
    reach
}
