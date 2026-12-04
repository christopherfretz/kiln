//! Order-independent request graph for unnamed local classes given a
//! typedef/alias name for linkage inside template instantiations (WP-4263).
//!
//! When a templated function `F` defines `typedef struct { ... } L;` (or an
//! alias naming an unnamed local class), clang instantiates `L`'s member
//! bodies and transitively every definition they require before instantiating
//! `L`'s typedef, caching their mangled names with `Ut_` (or `$_N`) for `L`.
//! Because clang's caching depends on TU-level instantiation order, kiln
//! instead computes the suppressed-tag set as an order-independent least
//! fixpoint over the instantiation request graph:
//!
//!   `tags(E) = (seed(E) ∪ ⋃_{U → E} tags(U)) \ pins(E)`
//!
//! - **Window**: opens in `Substituter::local_class` for an unnamed local
//!   class definition whose pattern has a `typedef_for_anon`, and closes when
//!   `set_typedef_for_anon` names the instantiated class (or when the opening
//!   unit finishes/fails).
//! - **Unit**: the innermost frame on `inst.stack` of kind `MemberFunction`,
//!   `FunctionSpec`, `StaticDataMember`, or `VarTemplateInit`.
//! - **Seed**: each member function defined by `Substituter::local_methods`
//!   receives every open window opened inside the current unit.
//! - **Pin**: a request made by unit `U` while a window `L` opened inside `U`
//!   is still open (i.e. from `L`'s class-level contexts such as default
//!   member initializers or default arguments) pins `E` to `L`'s typedef name,
//!   unless `E` is a local member function seeded with `L` (clang defines
//!   those inside the window whoever requests them).
//! - **Eligibility**: only user-provided instantiated functions (excluding
//!   implicit/in-class-defaulted/deleted/inheriting special members, lambda
//!   conversions/invokers, and non-generic lambda `operator()`) and
//!   instantiated variable template specializations / static data members
//!   write their tags into `Ast::templates.anon_window_tags`.

use kiln_ast::decl::DeclKind;
use kiln_ast::ids::ListId;
use kiln_ast::templates::SpecKind;
use kiln_ast::{DeclId, RawId};
use kiln_source::fx::FxHashMap;

use crate::Sema;
use crate::templ::stack::FrameKind;

/// Instantiation request graph and open-window stack for WP-4263.
///
/// Carried in `InstState` across PCH snapshot boundaries so a consumer TU
/// continues propagating tags from header-queued or header-seeded entities.
/// When no qualifying local class has been instantiated in the TU, `tracking`
/// stays `false` and every hook pays a single predictable branch with zero
/// allocation.
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct AnonWindowGraph {
    /// True once the first qualifying unnamed local class window has opened in
    /// this TU.
    pub(crate) tracking: bool,
    /// Currently open windows: `(class_first, opening_unit)`.
    /// Transient: empty at every snapshot point (`InstState::not_at_rest`).
    #[snap(skip)]
    pub(crate) open_windows: Vec<(DeclId, Option<DeclId>)>,
    /// Canonical first `DeclId` currently being dispatched directly by
    /// `Sema::instantiate_pending`, so Hook 2 does not record a redundant or
    /// spurious edge from whatever frame happens to sit on `inst.stack`.
    /// Transient: `None` at every snapshot point (`InstState::not_at_rest`).
    #[snap(skip)]
    pub(crate) pending_drain_target: Option<DeclId>,
    /// Request edges `U -> [E...]` (all canonical first `DeclId`s): while unit
    /// `U` was the innermost active unit, the definition of `E` was required.
    pub(crate) req_edges: FxHashMap<DeclId, Vec<DeclId>>,
    /// Pins `E -> [L...]` (canonical first `DeclId`s): `E` was requested from
    /// `L`'s class-level context while `L` was open inside the requesting unit.
    pub(crate) pins: FxHashMap<DeclId, Vec<DeclId>>,
    /// Seeds `L -> [E...]` (canonical first `DeclId`s): local-class member
    /// functions seeded with window `L`. Kept so a late pin (D6) can retract
    /// `L` and recompute exact least-fixpoint reachability for `L`.
    pub(crate) seeds: FxHashMap<DeclId, Vec<DeclId>>,
    /// Computed tag sets `E -> [L...]` (canonical first `DeclId`s, sorted and
    /// deduplicated by `DeclId::raw()`).
    pub(crate) tags: FxHashMap<DeclId, Vec<DeclId>>,
    /// Deferred vtable requesters keyed by canonical class `DeclId`:
    /// `(requesting_unit, active_pins)` recorded at `mark_vtable_used` and
    /// replayed when `define_used_vtables` marks the final overriders.
    pub(crate) vtable_requesters: FxHashMap<DeclId, Vec<(DeclId, Vec<DeclId>)>>,
}

/// Whether `kind` represents a definition-instantiation unit in the WP-4263
/// request graph (non-generic lambdas, class bodies, NSDMIs, exception specs,
/// and SFINAE frames are skipped so their requests belong to the unit around
/// them).
pub(crate) const fn is_anon_unit_frame(kind: FrameKind) -> bool {
    matches!(
        kind,
        FrameKind::MemberFunction
            | FrameKind::FunctionSpec
            | FrameKind::StaticDataMember
            | FrameKind::VarTemplateInit
    )
}

impl Sema<'_, '_> {
    /// The innermost active unit on `inst.stack` (canonical first `DeclId`),
    /// if any.
    pub(crate) fn anon_current_unit(&self) -> Option<DeclId> {
        self.inst
            .stack
            .frames
            .iter()
            .rev()
            .find(|f| is_anon_unit_frame(f.kind))
            .map(|f| self.ast.first(f.entity))
    }

    /// Opens a window for instantiated unnamed local class `local_class` if
    /// its pattern `pattern` has a typedef/alias name for linkage.
    pub(crate) fn open_anon_window(&mut self, local_class: DeclId, pattern: DeclId) {
        if !self.ast.decls.get(local_class).name().is_empty() {
            return;
        }
        if self.ast.decls.typedef_for_anon(self.ast.first(pattern)).is_none() {
            return;
        }
        let first = self.ast.first(local_class);
        let owner = self.anon_current_unit();
        self.inst.anon_window.tracking = true;
        self.inst.anon_window.open_windows.push((first, owner));
    }

    /// Closes the window for `local_class` once `set_typedef_for_anon` gives
    /// it its linkage name.
    pub(crate) fn close_anon_window(&mut self, local_class: DeclId) {
        if self.inst.anon_window.open_windows.is_empty() {
            return;
        }
        let first = self.ast.first(local_class);
        if let Some(pos) = self.inst.anon_window.open_windows.iter().rposition(|&(c, _)| c == first)
        {
            self.inst.anon_window.open_windows.remove(pos);
        }
    }

    /// Drops any unclosed windows opened by `unit` when `unit`'s stack frame
    /// finishes or unwinds on error.
    pub(crate) fn truncate_anon_windows_for(&mut self, unit: DeclId) {
        if self.inst.anon_window.open_windows.is_empty() {
            return;
        }
        let first = self.ast.first(unit);
        self.inst.anon_window.open_windows.retain(|&(_, owner)| owner != Some(first));
    }

    /// Active open windows whose `opening_unit == Some(unit)`.
    pub(crate) fn anon_pins_for_unit(&self, unit: DeclId) -> Vec<DeclId> {
        if self.inst.anon_window.open_windows.is_empty() {
            return Vec::new();
        }
        let mut pins = Vec::new();
        for &(win, owner) in &self.inst.anon_window.open_windows {
            if owner == Some(unit) && !pins.contains(&win) {
                pins.push(win);
            }
        }
        pins
    }

    /// Hook 3 (`Substituter::local_methods`): called before `method`'s own
    /// `MemberFunction` frame is pushed. Seeds `method` with every open window
    /// opened inside the current unit, and records the edge `unit -> method`.
    pub(crate) fn seed_local_method_anon_window(&mut self, method: DeclId) {
        if !self.inst.anon_window.tracking {
            return;
        }
        let target = self.ast.first(method);
        let unit = self.anon_current_unit();
        let seed_wins: Vec<DeclId> = self
            .inst
            .anon_window
            .open_windows
            .iter()
            .filter_map(|&(win, owner)| (owner == unit).then_some(win))
            .collect();
        for win in seed_wins {
            let entry = self.inst.anon_window.seeds.entry(win).or_default();
            if !entry.contains(&target) {
                entry.push(target);
            }
            // A seeded local method is never pinned for its own window (clang
            // defines local-class member bodies inside the window whoever
            // requests them; the row-28 pin is for entities instantiated after
            // the window). Drop a pin recorded before the seed, e.g. by a call
            // from `L`'s default member initializer, so the result does not
            // depend on which of the two came first.
            if let Some(pins) = self.inst.anon_window.pins.get_mut(&target) {
                pins.retain(|&p| p != win);
                if pins.is_empty() {
                    self.inst.anon_window.pins.remove(&target);
                }
            }
            self.propagate_anon_tag(target, win);
        }
        if let Some(u) = unit {
            self.record_anon_edge(u, target);
        }
    }

    /// Hooks 1 & 2: records a request from the current unit to `target` (plus
    /// pins for any window opened inside the current unit that is still open).
    pub(crate) fn note_anon_request(&mut self, target: DeclId) {
        if !self.inst.anon_window.tracking {
            return;
        }
        let Some(unit) = self.anon_current_unit() else { return };
        let target = self.ast.first(target);
        if unit == target {
            return;
        }
        let pins = self.anon_pins_for_unit(unit);
        for pin in pins {
            self.add_anon_pin(target, pin);
        }
        self.record_anon_edge(unit, target);
    }

    /// Hook 4: records a deferred request from explicit `requester` (with any
    /// pins that were active when the vtable was marked used) to `target`.
    pub(crate) fn note_anon_request_from(
        &mut self,
        requester: DeclId,
        pins: &[DeclId],
        target: DeclId,
    ) {
        if !self.inst.anon_window.tracking {
            return;
        }
        let requester = self.ast.first(requester);
        let target = self.ast.first(target);
        if requester == target {
            return;
        }
        for &pin in pins {
            self.add_anon_pin(target, pin);
        }
        self.record_anon_edge(requester, target);
    }

    /// Hook 2 guard: records a request to `target` unless this call is the
    /// direct dispatch from `Sema::instantiate_pending` for `target`.
    pub(crate) fn note_anon_inst_entry(&mut self, target: DeclId) {
        if !self.inst.anon_window.tracking {
            return;
        }
        let first = self.ast.first(target);
        if self.inst.anon_window.pending_drain_target == Some(first) {
            self.inst.anon_window.pending_drain_target = None;
            return;
        }
        self.note_anon_request(first);
    }

    /// Whether variable `v` is an instantiated variable definition tracked by
    /// the WP-4263 request graph (variable template specialization or static
    /// data member of a class template specialization; never a static local).
    pub(crate) fn is_anon_trackable_var(&self, v: DeclId) -> bool {
        let first = self.ast.first(v);
        if self.kind_of(first) != DeclKind::Var {
            return false;
        }
        if let Some((_, s)) = self.ast.spec_info(first) {
            return s.kind != SpecKind::ExplicitSpecialization;
        }
        self.ast.instantiated_from(first).is_some()
            && self.is_in_record_ctx(first)
            && self.inst_owner(first).is_some()
    }

    /// Whether `first` is eligible to carry `Ast::templates.anon_window_tags`
    /// (§2.1 of the WP-4263 design).
    fn is_anon_eligible(&self, first: DeclId) -> bool {
        match self.kind_of(first) {
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => {
                if self.ast.instantiated_from(first).is_none() {
                    return false;
                }
                if self
                    .ast
                    .spec_info(first)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                {
                    return false;
                }
                if !self.is_user_provided(first) {
                    return false;
                }
                if self.ast.closure_thunk(first).is_some() {
                    return false;
                }
                if self.is_lambda_call_op(first) && self.ast.spec_info(first).is_none() {
                    return false;
                }
                true
            }
            DeclKind::Var => self.is_anon_trackable_var(first),
            _ => false,
        }
    }

    /// Records edge `from -> to` and pushes any existing tags of `from` to
    /// `to` (online worklist propagation).
    fn record_anon_edge(&mut self, from: DeclId, to: DeclId) {
        if from == to {
            return;
        }
        let edges = self.inst.anon_window.req_edges.entry(from).or_default();
        if edges.contains(&to) {
            return;
        }
        edges.push(to);
        let from_tags = self.inst.anon_window.tags.get(&from).cloned();
        if let Some(tags) = from_tags {
            for tag in tags {
                self.propagate_anon_tag(to, tag);
            }
        }
    }

    /// Adds pin `(target, tag)`. If `target` already received `tag` via an
    /// earlier path (D6), retracts `tag` across the graph and recomputes its
    /// exact least fixpoint from `seeds[tag]`.
    fn add_anon_pin(&mut self, target: DeclId, tag: DeclId) {
        // Local methods seeded with `tag` are never pinned to it (see
        // `seed_local_method_anon_window`).
        if self.inst.anon_window.seeds.get(&tag).is_some_and(|s| s.contains(&target)) {
            return;
        }
        let entry = self.inst.anon_window.pins.entry(target).or_default();
        if entry.contains(&tag) {
            return;
        }
        entry.push(tag);
        let had_tag = self.inst.anon_window.tags.get(&target).is_some_and(|t| t.contains(&tag));
        if !had_tag {
            return;
        }
        // Rare retraction path (D6): remove `tag` from all nodes that carried
        // it, update their AST lists, then re-propagate from `seeds[tag]`.
        let mut retracted = Vec::new();
        for (&entity, list) in &mut self.inst.anon_window.tags {
            if let Some(pos) = list.iter().position(|&t| t == tag) {
                list.remove(pos);
                retracted.push(entity);
            }
        }
        for entity in retracted {
            self.sync_anon_window_tags_to_ast(entity);
        }
        let seeds = self.inst.anon_window.seeds.get(&tag).cloned().unwrap_or_default();
        for seed in seeds {
            self.propagate_anon_tag(seed, tag);
        }
    }

    /// Propagates `tag` from `start` along `req_edges`, respecting `pins`, and
    /// keeps `Ast::templates.anon_window_tags` up to date for eligible nodes.
    fn propagate_anon_tag(&mut self, start: DeclId, tag: DeclId) {
        let mut work = vec![start];
        while let Some(cur) = work.pop() {
            if self.inst.anon_window.pins.get(&cur).is_some_and(|p| p.contains(&tag)) {
                continue;
            }
            let tags = self.inst.anon_window.tags.entry(cur).or_default();
            match tags.binary_search_by_key(&tag.raw(), |d| d.raw()) {
                Ok(_) => continue,
                Err(idx) => tags.insert(idx, tag),
            }
            self.sync_anon_window_tags_to_ast(cur);
            if let Some(nexts) = self.inst.anon_window.req_edges.get(&cur) {
                work.extend(nexts.iter().copied());
            }
        }
    }

    /// Synchronizes `entity`'s current tag slice into
    /// `Ast::templates.anon_window_tags` if `entity` is eligible.
    fn sync_anon_window_tags_to_ast(&mut self, entity: DeclId) {
        if !self.is_anon_eligible(entity) {
            return;
        }
        let list = match self.inst.anon_window.tags.get(&entity) {
            Some(v) if !v.is_empty() => self.ast.lists.push(v),
            _ => ListId::EMPTY,
        };
        self.ast.templates.set_anon_window_tags(entity, list);
    }
}
