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

use kiln_ast::written_refs::{SubstDelegation, SubstKeyId, WrittenRefs};
use kiln_ast::{ArgListId, DeclId};
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;

use super::{ChargeTarget, ExtentHolder, KeyScopeId};
use crate::Sema;

/// Written member name of an out-of-line member declaration whose qualifier
/// resolution missed and could attach the member to another class not covered
/// by a single class template's selection bit (spec/ast.md §18.14.11,
/// WP-5143).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(crate) enum OolMemberName {
    /// Ordinary identifier member name (`s`, `In`, `f`, `E`, `MT`).
    Ident(Symbol),
    /// Overloaded operator (`OverloadedOperator as u8`).
    Operator(u8),
    /// Constructor (`C::C`).
    Constructor,
    /// Destructor (`C::~C`).
    Destructor,
    /// Conversion function (`C::operator T`).
    Conversion,
    /// Any other member name kind.
    Other,
}

/// Key for an out-of-line member declaration whose nested-name-specifier
/// resolution missed (spec/ast.md §18.14.11, WP-5143).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(crate) struct OolOwnerKey {
    /// `false`: plain out-of-line member of a non-template class or explicit
    /// class specialization (can only attach to a member not defined
    /// in-class). `true`: explicit specialization of a member of a class
    /// template specialization, or explicit/partial specialization of a
    /// member template.
    pub(crate) spec: bool,
    /// The member's written name, invariant across candidate owner classes.
    pub(crate) name: OolMemberName,
}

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
    /// An out-of-line member declaration whose qualifier resolution ended
    /// clear while waiting on a late charge (`TemplState::ool_owner_miss`,
    /// WP-5143).
    OolOwner(OolOwnerKey),
    /// A plain (`spec = false`) out-of-line member whose attached definition
    /// arrived through a qualifier that ended clear while waiting on a late
    /// charge (`TemplState::ool_missed_defs`, canonical first declaration;
    /// WP-5143).
    OolDef(DeclId),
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

/// `list` sorted and deduplicated.
fn normalized(list: &[LateEdge]) -> Vec<LateEdge> {
    let mut v = list.to_vec();
    v.sort_unstable();
    v.dedup();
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
    pub(crate) fn late_read_edge(&self, e: LateEdge) {
        self.late_queue(LateSource::Edge(e));
    }

    fn late_queue(&self, source: LateSource) {
        if self.key_scopes.reads_muted.get() != 0 || !self.late_recording() {
            return;
        }
        let (holder, tees) = self.extent_holder_tees();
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
    fn late_body_pending(&self) -> bool {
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
        } else if matches!(n, LateNode::OolOwner(_) | LateNode::OolDef(_)) {
            self.key_scopes.late_ool.set(2);
        }
    }

    /// Whether some out-of-line member owner or missed-definition bit is
    /// pending: scanned once, then kept by [`Self::note_late_node`].
    fn late_ool_pending(&self) -> bool {
        let nodes = &self.templ.late.nodes;
        if nodes.is_empty() {
            return false;
        }
        match self.key_scopes.late_ool.get() {
            0 => {
                let any =
                    nodes.keys().any(|n| matches!(n, LateNode::OolOwner(_) | LateNode::OolDef(_)));
                self.key_scopes.late_ool.set(if any { 2 } else { 1 });
                any
            }
            state => state == 2,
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

    /// Out-of-line member owner fact (spec/ast.md §18.14.11, WP-5143):
    /// whether `key` is set in `TemplState::ool_owner_miss`; with `late`,
    /// a clear pending one is read ([`Self::late_read`]).
    #[inline]
    pub(crate) fn ool_owner_fact(&self, key: OolOwnerKey, late: bool) -> bool {
        let set = !self.templ.ool_owner_miss.is_empty() && self.templ.ool_owner_miss.contains(&key);
        if !set && late {
            self.late_read(LateNode::OolOwner(key));
        }
        set
    }

    /// Out-of-line missed-definition fact (spec/ast.md §18.14.11, WP-5143):
    /// whether canonical member `d` received its definition through a missed
    /// qualifier (`TemplState::ool_missed_defs`); with `late`, a clear
    /// pending one is read ([`Self::late_read`]).
    #[inline]
    pub(crate) fn ool_def_fact(&self, d: DeclId, late: bool) -> bool {
        let set = !self.templ.ool_missed_defs.is_empty() && self.templ.ool_missed_defs.contains(&d);
        if !set && late {
            self.late_read(LateNode::OolDef(d));
        }
        set
    }

    /// Whether no out-of-line member owner or missed-definition bit is set
    /// and no late out-of-line bit is pending.
    #[inline]
    pub(crate) fn no_ool_owner_bits(&self) -> bool {
        self.templ.ool_owner_miss.is_empty()
            && self.templ.ool_missed_defs.is_empty()
            && !self.late_ool_pending()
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
                .filter(|x| x.serial == target.serial && (!x.missed || ks.nns_audit_depth != 0))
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
            e @ LateEdge::Key(_) => {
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
        let (mut holder, mut tees) = self.extent_holder_tees();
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
            } else if matches!(n, LateNode::OolOwner(_) | LateNode::OolDef(_)) {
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
                for &e in list {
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

    /// The end of the unit (spec/ast.md §18.14.11, WP-5121): every
    /// waiting key that reaches, through its edges and the vertices they
    /// name, a key other than itself that is not certified (on its own
    /// account, a late charge such as a `diverged` repeat above all,
    /// through its delegations, or through its own wait) is charged one
    /// miss, as an eager reader of a set bit is. One pass, linear in the
    /// keys, their delegations and the graph's edges: the keys that are
    /// not certified are found by one propagation over the reliance graph
    /// with the wait edges added, every vertex then learns up to two of
    /// them it reaches (older vertices first, as edges only name older
    /// ones), and a waiting key is charged when one of its edges reaches
    /// one that is not itself. A key charged leaves the waiting set; the
    /// rest stays (a module image carries it to the importer, whose own end
    /// of unit settles again). Not at the end of a PCH prefix: the unit
    /// that includes it settles.
    pub fn settle_late_charges(&mut self) {
        if self.tu_prefix
            || self.templ.late.keys.is_empty()
            || !self.ast.written_refs.subst_keys_on()
        {
            return;
        }
        let refs = &self.ast.written_refs;
        let late = &self.templ.late;
        let n = refs.subst_key_len();
        let nv = late.vertex_len();
        // The graph's slots: the committed keys, then the vertices.
        let slot = |e: &LateEdge| match *e {
            LateEdge::Key(d) => refs.subst_delegation_key(d).map(SubstKeyId::index),
            LateEdge::Vertex(v) => Some(n + v as usize),
        };
        let mut relied_by: Vec<Vec<u32>> = vec![Vec::new(); n + nv];
        let mut steps = 0usize;
        let own = refs.subst_reliance(&self.ast, |r, t| relied_by[t].push(r as u32));
        for v in 0..nv {
            for e in late.vertex(v as u32) {
                if let Some(t) = slot(e) {
                    relied_by[t].push((n + v) as u32);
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
        // Not certified: reached from a key that fails its own verdict.
        let mut open = vec![false; n + nv];
        let mut work: Vec<usize> = (0..n).filter(|&i| !own[i]).collect();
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
        drop(relied_by);
        let reach = vertex_reach(late, refs, &open, &mut steps);
        let reaches_other = |e: &LateEdge, k: usize| match *e {
            LateEdge::Key(d) => {
                refs.subst_delegation_key(d).is_some_and(|w| w.index() != k && open[w.index()])
            }
            LateEdge::Vertex(v) => reach[v as usize].iter().any(|&w| w != NONE && w as usize != k),
        };
        let charged: Vec<(SubstDelegation, SubstKeyId)> = waiting
            .into_iter()
            .filter(|&(d, id)| {
                let k = id.index();
                open[k] && late.keys[&d].iter().any(|e| reaches_other(e, k))
            })
            .collect();
        steps += charged.len();
        for (d, id) in charged {
            let _ = self.templ.late.keys.remove(&d);
            let _ = self.ast.written_refs.charge_subst_late(id);
        }
        self.ast.written_refs.note_subst_late_work(steps);
    }
}

/// No key, in a [`vertex_reach`] slot.
const NONE: u32 = u32::MAX;

/// For each vertex of `late`, up to two distinct keys that are not
/// certified (`open`, indexed by key, then by vertex past the keys) it
/// reaches through vertices alone, computed in increasing vertex order
/// (an edge names only older vertices). Counts its steps.
fn vertex_reach(
    late: &LateBits,
    refs: &WrittenRefs,
    open: &[bool],
    steps: &mut usize,
) -> Vec<[u32; 2]> {
    let n = refs.subst_key_len();
    let add = |s: &mut [u32; 2], k: u32| {
        if s[0] == NONE {
            s[0] = k;
        } else if s[0] != k && s[1] == NONE {
            s[1] = k;
        }
    };
    let nv = late.vertex_len();
    let mut reach = vec![[NONE; 2]; nv];
    for v in 0..nv {
        if !open[n + v] {
            continue;
        }
        let mut s = [NONE; 2];
        for e in late.vertex(v as u32) {
            if s[1] != NONE {
                break;
            }
            *steps += 1;
            match *e {
                LateEdge::Key(d) => {
                    if let Some(k) = refs.subst_delegation_key(d)
                        && open[k.index()]
                    {
                        add(&mut s, k.index() as u32);
                    }
                }
                LateEdge::Vertex(w) => {
                    for k in reach[w as usize] {
                        if k != NONE {
                            add(&mut s, k);
                        }
                    }
                }
            }
        }
        reach[v] = s;
    }
    reach
}
