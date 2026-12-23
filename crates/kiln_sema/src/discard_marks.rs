//! Discarded-only marks on substitution keys (spec/ast.md §18.14.14,
//! WP-5127): a key formed only while overload resolution tried a candidate
//! that it then removed from the viable set.
//!
//! The mark is decided at the end of the unit by liveness over a use graph,
//! not by a flag set at formation, so it does not depend on the order of
//! memoized uses. Nodes: trials (one per candidate tried), memoized
//! entities (a class definition, a function template specialization's
//! signature) and key scopes (bound to their key at commit). An edge
//! `a -> b` says "whatever uses `a` uses `b`". A use from a live context
//! makes the node, and everything reachable from it, live. A viable trial
//! is a conduit of its context; a discarded trial is never used by
//! anything. At the end of the unit a key whose node is dead is marked and
//! names the outermost discarded trials that reach it.
//!
//! Every rule is fail-safe: what the graph does not understand is live,
//! and live means unmarked. The graph only listens; it never changes a
//! key, a row, an attempt, a place, a charge or a certificate.

use std::path::PathBuf;

use kiln_ast::written_refs::{
    DiscardMarks, DiscardTrial, DiscardTrialId, SelectionPlace, SubstKeyId, SubstKind,
};
use kiln_ast::{ArgListId, DeclId};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::overload::{
    Candidate, CandidateFailure, CandidateKind, IcsOptions, OverloadCandidateSet, Rewrite,
};
use crate::templ::stack::FrameKind;

/// The named roots per marked key; the rest are counted
/// ([`WrittenRefs::subst_discard_more`](kiln_ast::written_refs::WrittenRefs::subst_discard_more)).
const NAMED_ROOTS: usize = 16;

/// What the use graph of §18.14.14 does in a unit. [`DiscardCheck::Marks`]
/// and [`DiscardCheck::Off`] are selected by `-fkiln-discard-marks=on|off`
/// (and `FrontEndOptions::discard_marks`); [`DiscardCheck::Log`] and
/// [`DiscardCheck::Skip`] are hidden driver switches for the two-pass check
/// (spec/ast.md §18.14.14): pass 1 logs the outcome of every trial by
/// identity, pass 2 skips every trial whose identity was discarded each
/// time it was tried.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiscardCheck {
    /// Mark keys (the default whenever keys are recorded).
    #[default]
    Marks,
    /// No graph and no marks (`-fkiln-discard-marks=off`).
    Off,
    /// Mark keys and write every trial's identity and outcome to the file
    /// (`-fkiln-discard-trials-log=<path>`).
    Log(PathBuf),
    /// Skip every trial the file logged as always discarded, leaving a
    /// non-viable placeholder in its set (`-fkiln-discard-trials-skip=<path>`).
    Skip(PathBuf),
}

/// The context a formation or a use happens in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DmCtx {
    Live,
    Node(u32),
}

#[derive(Debug, Default)]
struct DmNode {
    live: bool,
    out: Vec<u32>,
    key: Option<SubstKeyId>,
}

#[derive(Debug)]
struct DmTrial {
    node: u32,
    /// The candidate's first declaration.
    cand: DeclId,
    /// The candidate set's location.
    at: Loc,
    parent: DmCtx,
    discarded: bool,
    done: bool,
    /// The selection place the trial resolved to (§18.14.12's sink).
    place: Option<SelectionPlace>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    Trial,
    Frame,
    Bracket,
}

#[derive(Debug)]
struct DmEntry {
    kind: EntryKind,
    /// `None` for a trial whose node is not materialized yet.
    ctx: Option<DmCtx>,
    cand: DeclId,
    loc: Loc,
    trial: u32,
    frame_depth: u32,
    scopes: u32,
    synth: u32,
    const_eval: u32,
}

/// What [`Sema::dm_fn_begin`] hands to [`Sema::dm_fn_end`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FnBracket {
    /// No trial is open: no bracket.
    None,
    /// A bracket in a live context.
    Live,
    /// A bracket with its own node.
    Node(u32),
}

/// What [`Sema::dm_trial_begin`] hands to [`Sema::dm_trial_end`].
#[derive(Debug)]
pub(crate) struct DmTrialMark {
    stack_len: usize,
    cands: usize,
    ident: Option<String>,
    skip: bool,
}

/// The two-pass check's state (§18.14.14).
#[derive(Debug, Default)]
struct TwoPass {
    log: Option<PathBuf>,
    discarded: FxHashSet<String>,
    viable: FxHashSet<String>,
    skip: Option<FxHashSet<String>>,
}

/// The use graph of a unit (§18.14.14), a field of the key-scope state.
#[derive(Debug, Default)]
pub(crate) struct UseGraph {
    off: bool,
    nodes: Vec<DmNode>,
    trials: Vec<DmTrial>,
    stack: Vec<DmEntry>,
    trial_depth: u32,
    key_nodes: FxHashMap<SubstKeyId, u32>,
    entity_nodes: FxHashMap<(DeclId, u8), u32>,
    two_pass: Option<Box<TwoPass>>,
}

/// An entity node's kind: a class definition.
const ENTITY_CLASS: u8 = 0;
/// An entity node's kind: a function template specialization's signature.
const ENTITY_FN_SPEC: u8 = 1;

impl Sema<'_, '_> {
    /// Sets what the use graph does (§18.14.14). A skip file that cannot be
    /// read skips nothing.
    pub fn set_discard_check(&mut self, c: DiscardCheck) {
        let g = &mut self.key_scopes.dm;
        g.off = c == DiscardCheck::Off;
        g.two_pass = match c {
            DiscardCheck::Marks | DiscardCheck::Off => None,
            DiscardCheck::Log(p) => Some(Box::new(TwoPass { log: Some(p), ..TwoPass::default() })),
            DiscardCheck::Skip(p) => {
                let mut d = FxHashSet::default();
                let mut v = FxHashSet::default();
                if let Ok(text) = std::fs::read_to_string(&p) {
                    for l in text.lines() {
                        if let Some(x) = l.strip_prefix("D|") {
                            d.insert(x.to_owned());
                        } else if let Some(x) = l.strip_prefix("V|") {
                            v.insert(x.to_owned());
                        }
                    }
                }
                d.retain(|x| !v.contains(x));
                Some(Box::new(TwoPass { skip: Some(d), ..TwoPass::default() }))
            }
        };
    }

    /// Whether the use graph listens: keys are recorded and the graph is
    /// not switched off.
    #[inline]
    pub(crate) fn dm_on(&self) -> bool {
        self.ast.written_refs.subst_keys_on() && !self.key_scopes.dm.off
    }

    fn dm_new_node(&mut self) -> u32 {
        let g = &mut self.key_scopes.dm;
        g.nodes.push(DmNode::default());
        u32::try_from(g.nodes.len() - 1).expect("use graph exhausted")
    }

    /// Makes `n` and everything reachable from it live. Each node is walked
    /// at most once in the unit.
    fn dm_make_live(&mut self, n: u32) {
        let g = &mut self.key_scopes.dm;
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            let node = &mut g.nodes[x as usize];
            if node.live {
                continue;
            }
            node.live = true;
            stack.append(&mut node.out);
        }
    }

    fn dm_is_live(&self, c: DmCtx) -> bool {
        match c {
            DmCtx::Live => true,
            DmCtx::Node(n) => self.key_scopes.dm.nodes[n as usize].live,
        }
    }

    /// `ctx` forms or uses node `n`.
    fn dm_use(&mut self, ctx: DmCtx, n: u32) {
        if self.key_scopes.dm.nodes[n as usize].live {
            return;
        }
        match ctx {
            DmCtx::Node(c) if !self.key_scopes.dm.nodes[c as usize].live => {
                if c != n {
                    let out = &mut self.key_scopes.dm.nodes[c as usize].out;
                    if out.last() != Some(&n) {
                        out.push(n);
                    }
                }
            }
            _ => self.dm_make_live(n),
        }
    }

    /// The rollback rule (§18.14.5, §18.14.14): every node bound to a key
    /// at or above the lowest key a rollback dropped, and every entity node
    /// of a declaration above its mark, goes live and loses its binding; a
    /// trial whose candidate is above the mark goes live; a trial place the
    /// rollback dropped is forgotten. The graph forgets by going live; it
    /// never rebinds.
    fn dm_sync_rollback(&mut self) {
        let Some((floor, m)) = self.ast.written_refs.take_discard_rollback() else { return };
        let wr = &self.ast.written_refs;
        let g = &mut self.key_scopes.dm;
        let mut live: Vec<u32> = Vec::new();
        if floor != u32::MAX {
            g.key_nodes.retain(|k, n| {
                if k.index() >= floor as usize {
                    live.push(*n);
                    false
                } else {
                    true
                }
            });
            for &n in &live {
                g.nodes[n as usize].key = None;
            }
        }
        g.entity_nodes.retain(|&(d, _), n| {
            if d.index() > m.decls {
                live.push(*n);
                false
            } else {
                true
            }
        });
        for t in &mut g.trials {
            if t.cand.index() > m.decls {
                live.push(t.node);
            }
            let stale = t.place.is_some_and(|p| match p {
                SelectionPlace::Written(w) => w.index() >= m.entries as usize,
                SelectionPlace::TokenLess(r) => r.index() >= m.token_less as usize,
                SelectionPlace::Spec(_) => !wr.is_selection_place_live(p),
                SelectionPlace::Subst(k) => k.index() >= floor as usize,
                SelectionPlace::SpecEntry { spec, entry } => {
                    entry.index() >= m.entries as usize || spec.index() > m.decls
                }
            });
            if stale {
                t.place = None;
            }
        }
        for n in live {
            self.dm_make_live(n);
        }
    }

    /// The context given the stack prefix `..=idx` and the stamps
    /// `(scopes, synth, const_eval)` (§18.14.14 rule "contexts").
    fn dm_ctx_at(&mut self, idx: usize, scopes: u32, synth: u32, const_eval: u32) -> DmCtx {
        let e = &self.key_scopes.dm.stack[idx];
        if synth > e.synth || const_eval > e.const_eval {
            return DmCtx::Live;
        }
        if scopes > e.scopes {
            let n = self.key_scopes.scopes.get(scopes as usize - 1).map_or(0, |s| s.dm_node);
            return if n == 0 { DmCtx::Live } else { DmCtx::Node(n - 1) };
        }
        if let Some(c) = e.ctx {
            return c;
        }
        // An unmaterialized trial: its parent is the context at its begin.
        let (es, ey, ec, cand, at) = (e.scopes, e.synth, e.const_eval, e.cand, e.loc);
        let parent = if idx == 0 { DmCtx::Live } else { self.dm_ctx_at(idx - 1, es, ey, ec) };
        let node = self.dm_new_node();
        let g = &mut self.key_scopes.dm;
        g.trials.push(DmTrial {
            node,
            cand,
            at,
            parent,
            discarded: false,
            done: false,
            place: None,
        });
        g.stack[idx].trial = u32::try_from(g.trials.len() - 1).expect("use graph exhausted");
        g.stack[idx].ctx = Some(DmCtx::Node(node));
        DmCtx::Node(node)
    }

    /// The current context (materializes the innermost trial if needed).
    fn dm_ctx(&mut self) -> DmCtx {
        let len = self.key_scopes.dm.stack.len();
        if len == 0 {
            return DmCtx::Live;
        }
        let scopes = self.key_scopes.scopes.len() as u32;
        let synth = self.synth.len() as u32;
        let ce = self.key_scopes.const_eval_stamps.len() as u32;
        self.dm_ctx_at(len - 1, scopes, synth, ce)
    }

    fn dm_push_entry(&mut self, kind: EntryKind, ctx: Option<DmCtx>, cand: DeclId, loc: Loc) {
        let e = DmEntry {
            kind,
            ctx,
            cand,
            loc,
            trial: u32::MAX,
            frame_depth: self.inst.stack.frames.len() as u32,
            scopes: self.key_scopes.scopes.len() as u32,
            synth: self.synth.len() as u32,
            const_eval: self.key_scopes.const_eval_stamps.len() as u32,
        };
        self.key_scopes.dm.stack.push(e);
    }

    /// The two-pass check's identity of a trial: the candidate set's
    /// location and kind, the candidate, the argument types and value
    /// categories, the target and the explicit template arguments.
    fn dm_identity(
        &self,
        set: &OverloadCandidateSet,
        cand: DeclId,
        extra: Option<kiln_ast::QualType>,
        explicit: Option<ArgListId>,
        tag: &str,
    ) -> String {
        use std::fmt::Write as _;
        let names = kiln_ast::diag_names::DiagNames::of_ast(&self.ast);
        let mut s =
            format!("{tag}|{:?}|{:?}|{:?}|", set.loc, set.kind, self.ast.decls.get(cand).loc());
        s.push_str(&kiln_ast::written_refs::WrittenRefs::discard_candidate_name(&self.ast, cand));
        s.push('|');
        for a in set.args.iter().chain(set.object.iter()) {
            let _ = write!(
                s,
                "{}:{:?}:{}:{},",
                names.type_arg(a.ty, None),
                a.vk,
                u8::from(a.npc),
                u8::from(a.list.is_some())
            );
        }
        if let Some(t) = extra {
            let _ = write!(s, "->{}", names.type_arg(t, None));
        }
        let _ = write!(s, "->{}", names.type_arg(set.target, None));
        if let Some(l) = explicit {
            let n2 = kiln_ast::diag_names::DiagNames::of_ast(&self.ast).canonical_args();
            s.push_str("|x");
            n2.write_spec_args(&n2, cand, l, &mut s);
        }
        s
    }

    /// Rule T: a candidate is about to be tried for `set`.
    fn dm_trial_begin(
        &mut self,
        set: &OverloadCandidateSet,
        cand: DeclId,
        extra: Option<kiln_ast::QualType>,
        explicit: Option<ArgListId>,
        tag: &str,
    ) -> Option<DmTrialMark> {
        if !self.dm_on() {
            return None;
        }
        let mut ident = None;
        let mut skip = false;
        if self.key_scopes.dm.two_pass.is_some() {
            let id = self.dm_identity(set, cand, extra, explicit, tag);
            if let Some(tp) = &self.key_scopes.dm.two_pass
                && tp.skip.as_ref().is_some_and(|sk| sk.contains(&id))
            {
                skip = true;
            }
            ident = Some(id);
        }
        let mark = DmTrialMark {
            stack_len: self.key_scopes.dm.stack.len(),
            cands: set.cands.len(),
            ident,
            skip,
        };
        if skip {
            return Some(mark);
        }
        // A function template is named by its pattern, as a function key
        // names it: its parameter types tell overloaded templates apart.
        let named = self.ast.template_info(cand).and_then(|t| t.pattern).unwrap_or(cand);
        let first = self.ast.first(named);
        self.dm_push_entry(EntryKind::Trial, None, first, set.loc);
        self.key_scopes.dm.trial_depth += 1;
        Some(mark)
    }

    /// Rule T: the trial is over. Discarded when it pushed candidates and
    /// none of them is viable; otherwise a conduit of its context.
    fn dm_trial_end(&mut self, mark: Option<DmTrialMark>, set: &mut OverloadCandidateSet) {
        let Some(mark) = mark else { return };
        if mark.skip {
            return;
        }
        let pushed = set.cands.get(mark.cands..).unwrap_or(&[]);
        let discarded = !pushed.is_empty() && pushed.iter().all(|c| !c.viable);
        if discarded && cfg!(debug_assertions) {
            // Checked at selection (`best_viable`): an outcome flip would
            // make this trial's marks wrong (§18.14.14).
            set.dm_discarded.extend(mark.cands as u32..set.cands.len() as u32);
        }
        let g = &mut self.key_scopes.dm;
        if let (Some(id), Some(tp)) = (mark.ident, g.two_pass.as_mut())
            && tp.log.is_some()
        {
            if discarded {
                tp.discarded.insert(id);
            } else {
                tp.viable.insert(id);
            }
        }
        g.trial_depth -= 1;
        let entry = g.stack.get(mark.stack_len).map(|e| (e.ctx, e.trial));
        g.stack.truncate(mark.stack_len);
        let Some((Some(DmCtx::Node(node)), trial)) = entry else { return };
        let t = &mut g.trials[trial as usize];
        t.done = true;
        t.discarded = discarded;
        let parent = t.parent;
        if discarded {
            // Its place goes through the attempts' sink (§18.14.12).
            self.note_discarded_trial(trial);
        } else {
            self.dm_use(parent, node);
        }
    }

    /// The sink resolved discarded trial `trial` to `place`; the first
    /// resolution is kept.
    pub(crate) fn dm_place_trial(&mut self, trial: u32, place: SelectionPlace) {
        self.dm_sync_rollback();
        if let Some(t) = self.key_scopes.dm.trials.get_mut(trial as usize)
            && t.place.is_none()
        {
            t.place = Some(place);
        }
    }

    /// Whether discarded trial `trial` has a place already.
    pub(crate) fn dm_trial_placed(&self, trial: u32) -> bool {
        self.key_scopes.dm.trials.get(trial as usize).is_some_and(|t| t.place.is_some())
    }

    /// Rule F: an instantiation frame was pushed. Outside a trial (always
    /// with keys or marks off) this is one branch.
    #[inline]
    pub(crate) fn dm_frame_pushed(&mut self, kind: FrameKind, entity: DeclId) {
        if self.key_scopes.dm.trial_depth != 0 {
            self.dm_frame_pushed_in_trial(kind, entity);
        }
    }

    #[inline(never)]
    fn dm_frame_pushed_in_trial(&mut self, kind: FrameKind, entity: DeclId) {
        match kind {
            FrameKind::ClassInstantiation | FrameKind::MemberClass => {
                if self.dm_entity_begin(entity, ENTITY_CLASS)
                    && let Some(e) = self.key_scopes.dm.stack.last_mut()
                {
                    e.kind = EntryKind::Frame;
                }
            }
            // Substitution steps re-run (or re-reported through their own
            // key) at every use: transparent.
            FrameKind::DeducedArgSubstitution
            | FrameKind::ExplicitArgSubstitution
            | FrameKind::PriorArgSubstitution
            | FrameKind::DefaultTemplateArg
            | FrameKind::PartialSpecDeduction
            | FrameKind::AliasTemplate
            | FrameKind::ConstraintsCheck
            | FrameKind::ConceptCheck
            | FrameKind::ConstraintSubstitution
            | FrameKind::RequirementInstantiation => {}
            // Every other kind, including any added later, is opaque: what
            // forms inside is live.
            _ => self.dm_push_entry(EntryKind::Frame, Some(DmCtx::Live), entity, Loc::INVALID),
        }
    }

    /// Rule F: an instantiation frame was popped. Outside a trial this is
    /// one branch.
    #[inline]
    pub(crate) fn dm_frame_popped(&mut self) {
        if self.key_scopes.dm.trial_depth != 0 {
            self.dm_frame_popped_in_trial();
        }
    }

    #[inline(never)]
    fn dm_frame_popped_in_trial(&mut self) {
        let depth = self.inst.stack.frames.len() as u32 + 1;
        let g = &mut self.key_scopes.dm;
        if g.stack.last().is_some_and(|e| e.kind == EntryKind::Frame && e.frame_depth == depth) {
            let _ = g.stack.pop();
        }
    }

    /// Rule E: opens the bracket of memoized entity `(entity, k)` inside a
    /// trial; whether it pushed one.
    fn dm_entity_begin(&mut self, entity: DeclId, k: u8) -> bool {
        if self.key_scopes.dm.trial_depth == 0 {
            return false;
        }
        self.dm_sync_rollback();
        let key = (self.ast.first(entity), k);
        let ctx = self.dm_ctx();
        let existing = self.key_scopes.dm.entity_nodes.get(&key).copied();
        let here = if self.dm_is_live(ctx) {
            if let Some(m) = existing {
                self.dm_make_live(m);
            }
            DmCtx::Live
        } else {
            let n = if let Some(m) = existing {
                m
            } else {
                let n = self.dm_new_node();
                self.key_scopes.dm.entity_nodes.insert(key, n);
                n
            };
            self.dm_use(ctx, n);
            DmCtx::Node(n)
        };
        self.dm_push_entry(EntryKind::Bracket, Some(here), entity, Loc::INVALID);
        true
    }

    fn dm_entity_end(&mut self, pushed: bool) {
        if pushed {
            let g = &mut self.key_scopes.dm;
            if g.stack.last().is_some_and(|e| e.kind == EntryKind::Bracket) {
                let _ = g.stack.pop();
            }
        }
    }

    /// Rule E: brackets the definition of class specialization `spec`.
    pub(crate) fn dm_class_begin(&mut self, spec: DeclId) -> bool {
        self.dm_entity_begin(spec, ENTITY_CLASS)
    }

    /// Rule E: brackets the explicit-specifier completion of function
    /// template specialization `spec`.
    pub(crate) fn dm_fn_spec_begin(&mut self, spec: DeclId) -> bool {
        self.dm_entity_begin(spec, ENTITY_FN_SPEC)
    }

    /// Closes a bracket of [`Self::dm_class_begin`] or
    /// [`Self::dm_fn_spec_begin`].
    pub(crate) fn dm_bracket_end(&mut self, pushed: bool) {
        self.dm_entity_end(pushed);
    }

    /// Rule E: the current context uses class definition `spec` (a
    /// completion request, first or repeated), except from inside its own
    /// definition.
    pub(crate) fn dm_use_class(&mut self, spec: DeclId) {
        self.dm_use_entity(spec, ENTITY_CLASS);
    }

    /// Rule E: the current context uses function template specialization
    /// `spec` (a hit of the specialization memo).
    pub(crate) fn dm_use_fn_spec(&mut self, spec: DeclId) {
        self.dm_use_entity(spec, ENTITY_FN_SPEC);
    }

    fn dm_use_entity(&mut self, entity: DeclId, k: u8) {
        if self.key_scopes.dm.entity_nodes.is_empty() {
            return;
        }
        self.dm_sync_rollback();
        let first = self.ast.first(entity);
        let Some(&m) = self.key_scopes.dm.entity_nodes.get(&(first, k)) else { return };
        if self.key_scopes.dm.nodes[m as usize].live {
            return;
        }
        if k == ENTITY_CLASS
            && self
                .defining
                .iter()
                .chain(&self.suspended_defining)
                .any(|&x| self.ast.first(x) == first)
        {
            // A read from inside the class's own definition.
            return;
        }
        let ctx = self.dm_ctx();
        self.dm_use(ctx, m);
    }

    /// Rule E: opens the bracket of a function template specialization's
    /// signature whose declaration is not known yet.
    pub(crate) fn dm_fn_begin(&mut self) -> FnBracket {
        if self.key_scopes.dm.trial_depth == 0 {
            return FnBracket::None;
        }
        let ctx = self.dm_ctx();
        let tu = self.ast.tu;
        if self.dm_is_live(ctx) {
            self.dm_push_entry(EntryKind::Bracket, Some(DmCtx::Live), tu, Loc::INVALID);
            return FnBracket::Live;
        }
        let n = self.dm_new_node();
        self.dm_use(ctx, n);
        self.dm_push_entry(EntryKind::Bracket, Some(DmCtx::Node(n)), tu, Loc::INVALID);
        FnBracket::Node(n)
    }

    /// Closes [`Self::dm_fn_begin`]'s bracket and binds its node to the
    /// specialization of `tmpl` for `canonical`, if one exists now.
    pub(crate) fn dm_fn_end(&mut self, mark: FnBracket, tmpl: DeclId, canonical: ArgListId) {
        if mark == FnBracket::None {
            return;
        }
        {
            let g = &mut self.key_scopes.dm;
            if g.stack.last().is_some_and(|e| e.kind == EntryKind::Bracket) {
                let _ = g.stack.pop();
            }
        }
        let FnBracket::Node(n) = mark else { return };
        let Some(s) = self.ast.templates.find_spec(tmpl, canonical) else { return };
        self.dm_sync_rollback();
        let key = (self.ast.first(s), ENTITY_FN_SPEC);
        match self.key_scopes.dm.entity_nodes.get(&key).copied() {
            Some(m) if m != n => {
                self.dm_use(DmCtx::Node(m), n);
                self.dm_use(DmCtx::Node(n), m);
            }
            Some(_) => {}
            None => {
                self.key_scopes.dm.entity_nodes.insert(key, n);
            }
        }
    }

    /// Rule S: a key scope opens. Its node + 1 (0: live) and whether it
    /// repeats an existing key.
    pub(crate) fn dm_scope_open(
        &mut self,
        kind: SubstKind,
        existing: Option<SubstKeyId>,
    ) -> (u32, bool) {
        if !self.dm_on() {
            return (0, false);
        }
        if !self.key_scopes.dm.key_nodes.is_empty() {
            self.dm_sync_rollback();
        }
        if self.key_scopes.dm.trial_depth == 0 {
            if let Some(k) = existing
                && let Some(&m) = self.key_scopes.dm.key_nodes.get(&k)
            {
                self.dm_make_live(m);
            }
            return (0, existing.is_some());
        }
        let ctx = self.dm_ctx();
        if let Some(k) = existing {
            return match self.key_scopes.dm.key_nodes.get(&k).copied() {
                Some(m) => {
                    self.dm_use(ctx, m);
                    (m + 1, true)
                }
                None => (0, true),
            };
        }
        if matches!(kind, SubstKind::VarInit | SubstKind::ConstexprBody) || self.dm_is_live(ctx) {
            return (0, false);
        }
        let n = self.dm_new_node();
        self.dm_use(ctx, n);
        (n + 1, false)
    }

    /// Rule S: a key scope closed, committing `key` (or none). `before` is
    /// the key count before the close; `conduit` says a keyless close
    /// leaves the scope a conduit of its context (a deduction that
    /// succeeded, failed or was rejected: nothing memoizes it but the
    /// specialization, a node of its own, and a failure is re-run at every
    /// use).
    pub(crate) fn dm_scope_closed(
        &mut self,
        n1: u32,
        skip: bool,
        key: Option<SubstKeyId>,
        before: usize,
        conduit: bool,
    ) {
        if n1 == 0 && self.key_scopes.dm.key_nodes.is_empty() {
            return;
        }
        if skip {
            return;
        }
        self.dm_sync_rollback();
        match key {
            Some(k) => {
                let pre = k.index() < before;
                let m = self.key_scopes.dm.key_nodes.get(&k).copied();
                match (n1, m) {
                    (0, Some(m)) => self.dm_make_live(m),
                    (0, None) => {}
                    (n, Some(m)) => {
                        if m != n - 1 {
                            self.dm_use(DmCtx::Node(m), n - 1);
                            self.dm_use(DmCtx::Node(n - 1), m);
                        }
                    }
                    (n, None) => {
                        if pre {
                            // The identity was live already.
                            self.dm_make_live(n - 1);
                        } else {
                            let g = &mut self.key_scopes.dm;
                            g.key_nodes.insert(k, n - 1);
                            g.nodes[n as usize - 1].key = Some(k);
                        }
                    }
                }
            }
            None => {
                if n1 != 0 && !conduit {
                    self.dm_make_live(n1 - 1);
                }
            }
        }
    }

    /// Rule S: the current home tries, substitutes or reuses `key` (every
    /// attempt stamp: first placements, repeats and cache reuse).
    #[inline]
    pub(crate) fn dm_use_key(&mut self, key: SubstKeyId) {
        if self.key_scopes.dm.key_nodes.is_empty() {
            return;
        }
        self.dm_sync_rollback();
        let Some(&m) = self.key_scopes.dm.key_nodes.get(&key) else { return };
        if self.key_scopes.dm.nodes[m as usize].live {
            return;
        }
        let ctx = self.dm_ctx();
        self.dm_use(ctx, m);
    }

    /// Rule Z: after the unit's last instantiation, decides the marks and
    /// hands them to the table. Writes the two-pass log when asked.
    pub fn finalize_discard_marks(&mut self) {
        if !self.dm_on() {
            return;
        }
        if let Some(tp) = &self.key_scopes.dm.two_pass
            && let Some(p) = &tp.log
        {
            let mut lines: Vec<String> = tp
                .discarded
                .iter()
                .map(|x| format!("D|{x}"))
                .chain(tp.viable.iter().map(|x| format!("V|{x}")))
                .collect();
            lines.sort_unstable();
            let mut text = lines.join("\n");
            text.push('\n');
            let _ = std::fs::write(p, text);
        }
        self.dm_sync_rollback();
        // A trial that never ended is no evidence.
        let open: Vec<u32> =
            self.key_scopes.dm.trials.iter().filter(|t| !t.done).map(|t| t.node).collect();
        for n in open {
            self.dm_make_live(n);
        }
        let marks = self.dm_decide();
        self.ast.written_refs.set_discard_marks(marks);
    }

    /// Rule Z's walk: the roots are the discarded trials whose context is
    /// live; a discarded trial under a dead context hangs under it. A key
    /// whose node is dead and reached from a root is marked, unless one of
    /// its roots has no place (fail closed).
    fn dm_decide(&self) -> DiscardMarks {
        let g = &self.key_scopes.dm;
        let mut child_trials: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut roots: Vec<u32> = Vec::new();
        for (i, t) in g.trials.iter().enumerate() {
            if !t.discarded || g.nodes[t.node as usize].live {
                continue;
            }
            match t.parent {
                DmCtx::Node(p) if !g.nodes[p as usize].live => {
                    child_trials.entry(p).or_default().push(i as u32);
                }
                _ => roots.push(i as u32),
            }
        }
        // Per keyed node: the named roots, the count of all roots, and
        // whether a root without a place reaches it.
        let mut named: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut count: FxHashMap<u32, u32> = FxHashMap::default();
        let mut poisoned: FxHashSet<u32> = FxHashSet::default();
        let mut unplaced = 0u32;
        let mut seen: Vec<u32> = vec![u32::MAX; g.nodes.len()];
        for &r in &roots {
            let t = &g.trials[r as usize];
            let placed = t.place.is_some_and(|p| self.ast.written_refs.is_selection_place_live(p));
            let mut reached_key = false;
            let mut stack = vec![t.node];
            while let Some(x) = stack.pop() {
                if seen[x as usize] == r || g.nodes[x as usize].live {
                    continue;
                }
                seen[x as usize] = r;
                if g.nodes[x as usize].key.is_some() {
                    reached_key = true;
                    *count.entry(x).or_default() += 1;
                    if placed {
                        let l = named.entry(x).or_default();
                        if l.len() < NAMED_ROOTS {
                            l.push(r);
                        }
                    } else {
                        poisoned.insert(x);
                    }
                }
                stack.extend(g.nodes[x as usize].out.iter().copied());
                if let Some(ts) = child_trials.get(&x) {
                    stack.extend(ts.iter().map(|&t| g.trials[t as usize].node));
                }
            }
            if reached_key && !placed {
                unplaced += 1;
            }
        }
        let mut out = DiscardMarks { unplaced, ..DiscardMarks::default() };
        let mut ids: FxHashMap<u32, DiscardTrialId> = FxHashMap::default();
        let mut keyed: Vec<(SubstKeyId, u32)> =
            named.keys().filter_map(|&x| g.nodes[x as usize].key.map(|k| (k, x))).collect();
        keyed.sort_unstable();
        for (k, x) in keyed {
            if poisoned.contains(&x) {
                continue;
            }
            let l = &named[&x];
            for &r in l {
                let id = *ids.entry(r).or_insert_with(|| {
                    let t = &g.trials[r as usize];
                    out.trials.push(DiscardTrial {
                        candidate: t.cand,
                        place: t.place.expect("a named root is placed"),
                        at: t.at,
                    });
                    DiscardTrialId::from_index(out.trials.len() - 1)
                });
                out.marks.push((k, id));
            }
            let more = count[&x] - l.len() as u32;
            if more != 0 {
                out.more.push((k, more));
            }
        }
        out
    }

    // The four funnels (spec/sema-overload.md §10.1): the only places a
    // candidate of a declared function is added to a set. Each is a trial
    // of rule T around its body; with keys or marks off it is one flag
    // check before the body, and the trial is out of line.

    /// A candidate function tried for `set`; the candidate, unless none
    /// was added: the defaulted comparison being defined
    /// ([class.compare.default], `OverloadCandidateSet::exclude`), a
    /// defaulted move operation defined as deleted, or a non-default
    /// `target` version. A caller writes to the candidate it added through
    /// this result, or by an index taken before the call; never through the
    /// last candidate of the set (WP-5610).
    pub(crate) fn add_candidate<'s>(
        &mut self,
        set: &'s mut OverloadCandidateSet,
        f: DeclId,
        found: DeclId,
        kind: CandidateKind,
        first_opts: IcsOptions,
    ) -> Option<&'s mut Candidate> {
        let n = set.cands.len();
        let cm = self.begin_cand_attempt_bracket(set);
        if self.dm_on() {
            self.add_candidate_traced(set, f, found, kind, first_opts);
        } else {
            self.add_candidate_body(set, f, found, kind, first_opts);
        }
        self.end_cand_attempt_bracket(cm, set);
        set.added_since(n)
    }

    #[inline(never)]
    fn add_candidate_traced(
        &mut self,
        set: &mut OverloadCandidateSet,
        f: DeclId,
        found: DeclId,
        kind: CandidateKind,
        first_opts: IcsOptions,
    ) {
        let t = self.dm_trial_begin(set, f, None, None, "f");
        if t.as_ref().is_some_and(|t| t.skip) {
            dm_placeholder(set, f, found, kind);
        } else {
            self.add_candidate_body(set, f, found, kind, first_opts);
        }
        self.dm_trial_end(t, set);
    }

    /// A candidate function template tried for `set`; the candidate,
    /// unless none was added (an invalid template, or a specialization
    /// [`Self::add_candidate`] does not add).
    #[allow(clippy::too_many_arguments, reason = "add_template_candidate_body's")]
    pub(crate) fn add_template_candidate<'s>(
        &mut self,
        set: &'s mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        explicit: Option<ArgListId>,
        kind: CandidateKind,
        first_opts: IcsOptions,
        loc: Loc,
    ) -> Option<&'s mut Candidate> {
        let n = set.cands.len();
        let cm = self.begin_cand_attempt_bracket(set);
        if self.dm_on() {
            self.add_template_candidate_traced(set, ft, found, explicit, kind, first_opts, loc);
        } else {
            self.add_template_candidate_body(set, ft, found, explicit, kind, first_opts, loc);
        }
        self.end_cand_attempt_bracket(cm, set);
        set.added_since(n)
    }

    #[allow(clippy::too_many_arguments, reason = "add_template_candidate_body's")]
    #[inline(never)]
    fn add_template_candidate_traced(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        explicit: Option<ArgListId>,
        kind: CandidateKind,
        first_opts: IcsOptions,
        loc: Loc,
    ) {
        let tag = if explicit.is_some() { "tx" } else { "t" };
        let t = self.dm_trial_begin(set, ft, None, explicit, tag);
        if t.as_ref().is_some_and(|t| t.skip) {
            dm_placeholder(set, ft, found, kind);
        } else {
            self.add_template_candidate_body(set, ft, found, explicit, kind, first_opts, loc);
        }
        self.dm_trial_end(t, set);
    }

    /// A candidate conversion function tried for `set`.
    pub(crate) fn add_conversion_candidate(
        &mut self,
        set: &mut OverloadCandidateSet,
        f: DeclId,
        found: DeclId,
        to: kiln_ast::QualType,
        opts: IcsOptions,
    ) {
        let cm = self.begin_cand_attempt_bracket(set);
        if self.dm_on() {
            self.add_conversion_candidate_traced(set, f, found, to, opts);
        } else {
            self.add_conversion_candidate_body(set, f, found, to, opts);
        }
        self.end_cand_attempt_bracket(cm, set);
    }

    #[inline(never)]
    fn add_conversion_candidate_traced(
        &mut self,
        set: &mut OverloadCandidateSet,
        f: DeclId,
        found: DeclId,
        to: kiln_ast::QualType,
        opts: IcsOptions,
    ) {
        let t = self.dm_trial_begin(set, f, Some(to), None, "c");
        if t.as_ref().is_some_and(|t| t.skip) {
            dm_placeholder(set, f, found, CandidateKind::ConvFn);
        } else {
            self.add_conversion_candidate_body(set, f, found, to, opts);
        }
        self.dm_trial_end(t, set);
    }

    /// A candidate conversion function template tried for `set`.
    pub(crate) fn add_conversion_template_candidate(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        to: kiln_ast::QualType,
        opts: IcsOptions,
    ) {
        let cm = self.begin_cand_attempt_bracket(set);
        if self.dm_on() {
            self.add_conversion_template_candidate_traced(set, ft, found, to, opts);
        } else {
            self.add_conversion_template_candidate_body(set, ft, found, to, opts);
        }
        self.end_cand_attempt_bracket(cm, set);
    }

    #[inline(never)]
    fn add_conversion_template_candidate_traced(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        to: kiln_ast::QualType,
        opts: IcsOptions,
    ) {
        let t = self.dm_trial_begin(set, ft, Some(to), None, "ct");
        if t.as_ref().is_some_and(|t| t.skip) {
            dm_placeholder(set, ft, found, CandidateKind::ConvFn);
        } else {
            self.add_conversion_template_candidate_body(set, ft, found, to, opts);
        }
        self.dm_trial_end(t, set);
    }

    /// Debug check at selection (§18.14.14): no candidate a trial recorded
    /// as discarded became viable.
    pub(crate) fn dm_check_selection(set: &OverloadCandidateSet) {
        if cfg!(debug_assertions) {
            for &i in &set.dm_discarded {
                debug_assert!(
                    set.cands.get(i as usize).is_none_or(|c| !c.viable),
                    "a candidate of a trial recorded as discarded is viable at selection"
                );
            }
        }
    }
}

/// The two-pass check only: what a skipped trial leaves in its set, a
/// non-viable candidate with no conversion sequences.
fn dm_placeholder(set: &mut OverloadCandidateSet, f: DeclId, found: DeclId, kind: CandidateKind) {
    let n = set.ics.len() as u32;
    set.cands.push(Candidate {
        decl: Some(f),
        found,
        template: None,
        kind,
        ics: n..n,
        viable: false,
        failure: CandidateFailure::Explicit,
        rewrite: Rewrite::None,
        adl_only: false,
        ambiguous_mark: false,
        final_conv: None,
        builtin: [kiln_ast::QualType::ERROR; 2],
        deduction: None,
        explicit_nondep: 0,
    });
}

#[cfg(test)]
mod tests {
    use super::dm_placeholder;
    use crate::Sema;
    use crate::overload::{CandidateKind, OverloadCandidateSet};
    use crate::templ::stack::FrameKind;
    use crate::written_keys::DeductionClose;
    use kiln_ast::written_refs::{
        DeductionStep, FailReason, REF_DEPENDENT, RefLookup, RefQualifier, RefRole, ScopeRef,
        SelectionPlace, SubstKeyId, SubstRef, WrittenRef, WrittenRefId,
    };
    use kiln_ast::{DeclId, QualType};
    use kiln_source::{Loc, Span};

    fn with_sema(f: impl FnOnce(&mut Sema<'_, '_>)) {
        use crate::target::{Arch, Target};
        use kiln_ast::Ast;
        use kiln_ast::types::TypeContext;
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_source::symbol::Interner;
        use std::sync::Arc;
        let sm = kiln_source::SourceManager::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = Target::for_arch(Arch::X86_64);
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
        let mut sema = Sema::for_target(ast, &diags, target);
        sema.ast.written_refs.set_on(true);
        sema.ast.written_refs.set_keys_on(true);
        f(&mut sema);
    }

    fn fn_template(s: &mut Sema<'_, '_>) -> DeclId {
        use kiln_ast::DeclHead;
        use kiln_ast::decl::{DeclKind, FnSpec};
        use kiln_ast::names::DeclName;
        let head = DeclHead::new(s.ast.tu, DeclName::EMPTY, Loc::INVALID);
        let p = s.ast.builder().template_type_parm(head, 0, 0, false, false);
        let pattern = s.ast.builder().function(
            head,
            DeclKind::Function,
            QualType::ERROR,
            FnSpec::new(),
            None,
        );
        let plist = s.ast.builder().template_param_list(
            Loc::INVALID,
            Loc::INVALID,
            Loc::INVALID,
            0,
            &[p],
            None,
        );
        s.ast.builder().template_decl(DeclKind::FunctionTemplate, pattern, plist, None)
    }

    fn entry(s: &mut Sema<'_, '_>, lo: u32) -> WrittenRefId {
        s.ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(Loc::from_raw(lo), Loc::from_raw(lo + 1)),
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

    /// Commits a failed `Deduction` key of `ft` whose one row is `w`.
    fn failed_key(s: &mut Sema<'_, '_>, ft: DeclId, w: WrittenRefId) -> SubstKeyId {
        assert!(s.push_inst_frame(FrameKind::DeducedArgSubstitution, ft, ft, Loc::INVALID));
        let id = s.key_scope_open_deduction(ft).expect("opens");
        let r =
            ScopeRef { index: id.0, serial: s.key_scopes.scopes[id.0 as usize].serial, flags: 0 };
        s.key_scope_note_reach(r, w);
        let row = SubstRef {
            entry: w,
            entity: Some(ft),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        let _ = s.key_scope_push(r, row);
        let args = s.ast.types.arg_list(&[kiln_ast::types::TemplateArg::ty(QualType::INT)]);
        let k = s
            .close_deduction_key(
                id,
                DeductionClose::Failed {
                    args,
                    step: DeductionStep::Signature,
                    explicit_count: 0,
                    index: 0,
                    reason: FailReason::CONSTRAINT,
                    reached: &[w],
                    stable: true,
                    memo_spec: None,
                },
            )
            .expect("commits");
        s.pop_inst_frame();
        k
    }

    /// A discarded trial of `ft` that commits one key with row `w`, placed
    /// at `place`.
    fn discarded_trial(
        s: &mut Sema<'_, '_>,
        ft: DeclId,
        w: WrittenRefId,
        place: WrittenRefId,
    ) -> SubstKeyId {
        let mut set = OverloadCandidateSet::default();
        let t = s.dm_trial_begin(&set, ft, None, None, "t");
        let k = failed_key(s, ft, w);
        dm_placeholder(&mut set, ft, ft, CandidateKind::Function);
        s.dm_trial_end(t, &mut set);
        s.dm_place_trial(0, SelectionPlace::Written(place));
        k
    }

    /// The rollback rule (spec/ast.md §18.14.14, step 7 of WP-5127): a key
    /// a rollback drops loses its node, so a live key that later reuses its
    /// index is not marked; without the rollback the trial's key is marked.
    #[test]
    fn rollback_forgets_by_going_live() {
        // Control: the trial's key is marked.
        with_sema(|s| {
            let ft = fn_template(s);
            let w0 = entry(s, 10);
            let w1 = entry(s, 20);
            let k = discarded_trial(s, ft, w1, w0);
            s.finalize_discard_marks();
            assert_eq!(s.ast.written_refs.subst_discard_marks(k).len(), 1);
            assert_eq!(s.ast.written_refs.subst_discard_marked_len(), 1);
        });
        // Rollback past the trial's row: the key goes, the index is reused
        // by a key committed from live code, which stays unmarked.
        with_sema(|s| {
            let ft = fn_template(s);
            let w0 = entry(s, 10);
            let m = s.ast.written_ref_mark();
            let w1 = entry(s, 20);
            let k = discarded_trial(s, ft, w1, w0);
            s.ast.written_refs.truncate(m);
            let w2 = entry(s, 30);
            let k2 = failed_key(s, ft, w2);
            assert_eq!(k2, k, "the live key reuses the dropped key's index");
            assert!(s.key_scopes.dm.key_nodes.is_empty(), "the dropped key lost its node");
            s.finalize_discard_marks();
            assert_eq!(s.ast.written_refs.subst_discard_marked_len(), 0);
        });
        // Rollback past the trial's candidate: the trial goes live, and a
        // place the rollback dropped is forgotten.
        with_sema(|s| {
            let w0 = entry(s, 10);
            let m = s.ast.written_ref_mark();
            let ft = fn_template(s);
            let w1 = entry(s, 20);
            let wp = entry(s, 25);
            let _ = discarded_trial(s, ft, w1, wp);
            s.ast.written_refs.truncate(m);
            s.dm_sync_rollback();
            let g = &s.key_scopes.dm;
            assert!(g.nodes[g.trials[0].node as usize].live, "the trial went live");
            assert_eq!(g.trials[0].place, None, "its dropped place is forgotten");
            let _ = w0;
            s.finalize_discard_marks();
            assert_eq!(s.ast.written_refs.subst_discard_marked_len(), 0);
        });
    }

    /// Step 3's check at selection (spec/ast.md §18.14.14): a candidate of
    /// a trial recorded as discarded that is viable at selection fails a
    /// debug assertion.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "a candidate of a trial recorded as discarded is viable")]
    fn selection_asserts_a_discarded_trial_stays_non_viable() {
        with_sema(|s| {
            let ft = fn_template(s);
            let mut set = OverloadCandidateSet::default();
            dm_placeholder(&mut set, ft, ft, CandidateKind::Function);
            Sema::dm_check_selection(&set);
            set.dm_discarded.push(0);
            Sema::dm_check_selection(&set);
            set.cands[0].viable = true;
            Sema::dm_check_selection(&set);
        });
    }
}
