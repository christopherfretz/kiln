//! The sequence of a unit: what stands where in it, as far as code generation
//! asks. Two units with equal rows and equal sequences give the same answer
//! to each of these questions, so they emit everything in the same order,
//! whatever leads from one entity to the next.
//!
//! What code generation is handed, and when (`kiln_codegen`, `module.rs`):
//!
//! - a declaration at namespace scope, and a member with the class around it,
//!   where it stands (`emit_members`): an event;
//! - what an explicit instantiation definition instantiates, and a variable
//!   instantiated at a reference, at once, which is before the block that is
//!   still open there (`emit_parse_time_defs`): an entry with the number of
//!   events before the block;
//! - the early name of an internal instantiation, if it takes a first-use
//!   number, with the count of numbering steps before its open block or
//!   a marker when the walk does not reach the name;
//! - an implicit instantiation after all of the unit, in the order in which
//!   they were made (`emit_end_of_tu_instantiations`). Something that no live
//!   row holds can have asked for it;
//! - and a class is complete or not to what is emitted when a block ends
//!   (`class_incomplete_now`): the uses that can tell.

use kiln_abi::emission::{Emit, has_numbering_step};
use kiln_abi::mangle::{AnonIds, takes_first_use_number};
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind as K};
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::cover::Written;
use super::events::{OrderEvent, Recording};
use super::local::{embedded, holder};
use super::names::Names;
use super::order::{Emitted, Place};
use super::rows::{core_only, emitted_function, emitted_variable, is_alias};
use super::stream::{Stream, fact};
use super::{RowKind, RowState, UnknownReason};
use OrderEventKind as Entry;

/// No member reaches the name's end, or the name was finished at the
/// end of the unit. The latter is never reserved, even if a member
/// follows the last top-level end. No step count can equal this marker.
const NOT_RESERVED: u64 = u64::MAX;

/// What an entry of the sequence is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum OrderEventKind {
    /// A declaration without a definition.
    Declaration = 1,
    /// A definition.
    Definition = 2,
    /// An explicit instantiation definition, where it is written.
    Directive = 3,
    /// A variable instantiated at a reference.
    AtReference = 4,
    /// An explicit instantiation of what is defined only later.
    Late = 5,
    /// The name of a function, taken before its definition is emitted.
    Name = 6,
    /// An instantiation made at the end of the unit.
    AtEnd = 7,
    /// A live user paired with a class incomplete at emission.
    Completeness = 8,
}

/// The answers to the questions about a place that the events alone do not
/// give.
#[derive(Debug)]
pub(super) struct Positions {
    /// The live instantiations made at the end of the unit, in order.
    pub(super) at_end: Stream,
    /// The uses of a class that is not complete where they are emitted.
    pub(super) incomplete: Stream,
    /// Whether a name is taken before its function is emitted.
    pub(super) names: bool,
}

/// The digest of the unit's sequence, and the positions in it.
pub(super) fn sequence<'a>(
    emit: Emit<'a>,
    names: &mut Names<'a>,
    rows: &[Written],
    emitted: &[Emitted],
    recording: Option<&mut Recording>,
    mut scratch: AnonIds,
) -> (RowState, Result<Positions, UnknownReason>) {
    // The keys asked for here are no row's: a map that they reject is not
    // rejected for the rows.
    let rejected = names.rejected;
    let mut walk = Walk::new(emit, names, rows, recording);
    walk.unit(&mut scratch);
    let positions = walk.positions(rows, emitted);
    let Walk { out, .. } = walk; // outcome: open ok: the walk is over
    let clean = names.rejected == rejected;
    names.rejected = rejected;
    names.take_named();
    match positions {
        Ok(p) if clean => {
            let mut s = Stream::new();
            for part in [&out, &p.at_end, &p.incomplete] {
                s.u128(part.finish());
            }
            (RowState::Digest(core_only(&s)), Ok(p))
        }
        Ok(p) => (RowState::Unknown(OrderReason::MapRejected.reason()), Ok(p)),
        Err(r) => (RowState::Unknown(r), Err(r)),
    }
}

/// Why the order of a unit, or of two, is not known. All the texts are here.
#[derive(Clone, Copy, Debug)]
pub(super) enum OrderReason {
    /// Of two units: their sequences differ.
    Changed,
    /// Of the sequence of one unit.
    MapRejected,
    NoPlace,
    NamesWithoutKey,
    LocalClasses,
    /// Of the model of one unit (`order.rs`).
    ModelNames,
    ModelNotFollowed,
    ModelPlace,
    ModelUsedList,
}

impl OrderReason {
    pub(super) const fn reason(self) -> UnknownReason {
        fact(match self {
            Self::Changed => "order of declarations changed",
            Self::MapRejected => "order of a declaration whose name the map rejects",
            Self::NoPlace => "order of an instantiation without a known place",
            Self::NamesWithoutKey => "order of early names without a key",
            Self::LocalClasses => "order of retained members of instantiated local classes",
            Self::ModelNames => "the order model is not sure of this unit: early name",
            Self::ModelNotFollowed => {
                "the order model is not sure of this unit: use outside a function"
            }
            Self::ModelPlace => "the order model is not sure of this unit: place of a function",
            Self::ModelUsedList => "the order model is not sure of this unit: used list",
        })
    }
}

struct Walk<'w, 'a> {
    ast: &'a Ast,
    emit: Emit<'a>,
    names: &'w mut Names<'a>,
    recording: Option<&'w mut Recording>,
    live: FxHashSet<DeclId>,
    out: Stream,
    /// How many events are written.
    events: u64,
    /// Events and hand-overs at which a name can take a number.
    steps: u64,
    /// How many there were before the top-level declaration being walked.
    before: u64,
    /// How many classes are complete to what is emitted now.
    epoch: u32,
    /// The epoch of every declaration with an event, and of every entity
    /// handed over beside those, by first declaration.
    declared: FxHashMap<DeclId, u32>,
    handed: FxHashMap<DeclId, u32>,
    /// The variables instantiated at a reference, by the declaration they
    /// stand before or after.
    at_reference: FxHashMap<(DeclId, bool), Vec<DeclId>>,
    /// How many explicit instantiations by their place are not met yet.
    directives: usize,
    /// The first reason why the sequence is not known.
    lost: Option<OrderReason>,
}

impl<'w, 'a> Walk<'w, 'a> {
    fn new(
        emit: Emit<'a>,
        names: &'w mut Names<'a>,
        rows: &[Written],
        recording: Option<&'w mut Recording>,
    ) -> Self {
        let ast = emit.ast();
        let mut at_reference: FxHashMap<(DeclId, bool), Vec<DeclId>> = FxHashMap::default();
        for &(anchor, after, var) in ast.templates.ref_var_insts() {
            at_reference.entry((anchor, after)).or_default().push(ast.first(var));
        }
        Self {
            ast,
            emit,
            names,
            recording,
            live: rows.iter().map(|r| r.decl).collect(),
            out: Stream::new(),
            events: 0,
            steps: 0,
            before: 0,
            epoch: u32::MAX,
            declared: FxHashMap::default(),
            handed: FxHashMap::default(),
            at_reference,
            directives: ast.templates.explicit_member_insts_all().count(),
            lost: None,
        }
    }

    fn lose(&mut self, reason: OrderReason, when: bool) {
        if when {
            self.lost.get_or_insert(reason);
        }
    }

    /// The whole unit, as `run_tu` walks it.
    fn unit(&mut self, scratch: &mut AnonIds) {
        let ast = self.ast;
        let members: Vec<DeclId> = ast.decls.members(ast.tu).collect();
        let ends = top_level(ast, &members);
        // Each top-level declaration, with the numbering steps before it.
        let mut starts: Vec<(usize, u64)> = Vec::new();
        self.directives_after(ast.tu);
        self.epoch = ends.first().map_or(u32::MAX, |e| e.1);
        self.at_reference(ast.tu, true);
        for (i, (&d, &(end, epoch))) in members.iter().zip(&ends).enumerate() {
            self.epoch = epoch;
            if starts.last().is_none_or(|s| s.0 != end) {
                starts.push((end, self.steps));
            }
            self.before = self.events;
            self.at_reference(d, false);
            self.declaration(d);
            self.before = self.events;
            self.epoch = ends.get(i + 1).map_or(u32::MAX, |e| e.1);
            self.directives_after(d);
            self.at_reference(d, true);
        }
        self.before = self.events;
        self.epoch = u32::MAX;
        for &(anchor, after, _) in ast.templates.ref_var_insts() {
            self.at_reference(anchor, after);
        }
        for &d in ast.templates.late_explicit_insts() {
            self.hand_over(Entry::Late, ast.first(d));
        }
        self.lose(OrderReason::NoPlace, self.directives != 0);
        self.taken_names(&starts, scratch);
    }

    /// Declaration `top` and what is in it. The walk has a stack of its own.
    fn declaration(&mut self, top: DeclId) {
        let ast = self.ast;
        let mut stack = Vec::new();
        self.event(top);
        if is_scope(ast, top) {
            self.at_reference(top, true);
            stack.push((top, ast.decls.members(top)));
        }
        while let Some((scope, members)) = stack.last_mut() {
            let scope = *scope;
            let Some(d) = members.next() else {
                stack.pop();
                if scope != top {
                    self.directives_after(scope);
                    self.at_reference(scope, true);
                }
                continue;
            };
            self.at_reference(d, false);
            self.event(d);
            if is_scope(ast, d) {
                stack.push((d, ast.decls.members(d)));
            } else {
                self.directives_after(d);
                self.at_reference(d, true);
            }
        }
    }

    /// Writes `d` where it stands, if it declares an entity that can have a
    /// row. One without a key leaves its kind: if it is live, its row makes
    /// the unit unknown.
    fn event(&mut self, d: DeclId) {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let kind = node.kind();
        let defines = if kind.is_function() {
            ast.decls.function(d).is_some_and(|f| f.body.is_some())
        } else if kind == K::Var || kind == K::VarTemplateSpecialization {
            ast.is_var_definition(d)
        } else if is_class(kind) || kind == K::Enum {
            ast.definition(d) == Some(d)
        } else {
            return;
        };
        self.declared.insert(d, self.epoch);
        // The front end adds these when it needs them, at no written place.
        if node.has(DeclFlags::IMPLICIT)
            || spec_kind(ast, d) == Some(SpecKind::ImplicitInstantiation)
        {
            return;
        }
        let entry = if defines { Entry::Definition } else { Entry::Declaration };
        self.events += 1;
        self.steps += u64::from(has_numbering_step(ast, d));
        let explicit = spec_kind(ast, d) == Some(SpecKind::ExplicitInstantiationDefinition);
        self.entry(entry, Some(kind), d, explicit.then_some(self.before));
    }

    fn entry(&mut self, kind: Entry, declaration: Option<K>, d: DeclId, before: Option<u64>) {
        self.out.bytes(&[kind as u8, declaration.map_or(0, |k| k as u8)]);
        let key = self.names.decl_key(d).ok();
        match key {
            Some(k) => self.out.u128(k),
            None => self.out.byte(0),
        }
        if let Some(count) = before {
            self.out.u64(count);
        }
        if let Some(log) = &mut self.recording {
            log.push((
                OrderEvent { kind, key, declaration, before, embedded: false, class: None },
                Some(d),
            ));
        }
    }

    /// Something emitted before the top-level declaration that is open.
    fn hand_over(&mut self, entry: Entry, first: DeclId) {
        self.steps += 1;
        self.handed.entry(first).or_insert(self.epoch);
        self.entry(entry, None, first, Some(self.before));
    }

    fn directives_after(&mut self, d: DeclId) {
        for &m in self.ast.templates.explicit_member_insts_after(d) {
            self.directives = self.directives.saturating_sub(1);
            self.hand_over(Entry::Directive, self.ast.first(m));
        }
    }

    fn at_reference(&mut self, anchor: DeclId, after: bool) {
        for v in self.at_reference.remove(&(anchor, after)).unwrap_or_default() {
            if self.live.contains(&v) {
                self.hand_over(Entry::AtReference, v);
            }
        }
    }

    /// The names taken when a top-level declaration ends, before anything in
    /// it is emitted. They number the types without a name.
    fn taken_names(&mut self, starts: &[(usize, u64)], scratch: &mut AnonIds) {
        let ast = self.ast;
        let mut unkeyed = 0;
        for &(f, end) in ast.decls.fn_def_insts() {
            if !takes_a_name(self.emit, f) || !takes_first_use_number(ast, scratch, ast.first(f)) {
                continue;
            }
            // A live one makes the unit unknown. Two others cannot be told
            // from each other.
            if self.names.decl_key(f).is_err() && !self.live.contains(&ast.first(f)) {
                unkeyed += 1;
                self.lose(OrderReason::NamesWithoutKey, unkeyed > 1);
            }
            let at = starts.partition_point(|s| s.0 < end as usize);
            let reached = (end as usize) < ast.decls.top_level_ends().len();
            let before = starts.get(at).filter(|_| reached).map_or(NOT_RESERVED, |s| s.1);
            self.entry(Entry::Name, None, f, Some(before));
        }
    }

    fn positions(
        &mut self,
        rows: &[Written],
        emitted: &[Emitted],
    ) -> Result<Positions, UnknownReason> {
        let ast = self.ast;
        let mut at_end = Stream::new();
        for &d in ast.templates.end_of_tu_defs() {
            let first = ast.first(d);
            let held = embedded(ast, first);
            if !held && !self.live.contains(&first) {
                continue;
            }
            at_end.bytes(&[Entry::AtEnd as u8, u8::from(held)]);
            let key = match (
                self.names.decl_key(first),
                held.then(|| holder(self.emit, first)).flatten(),
            ) {
                (Ok(key), _) => Some(key), // outcome: open ok: the key says it all
                // What is in a function is instantiated in the order of its row.
                (Err(_), Some(h)) => self.names.decl_key(h).ok(),
                // A live row without a key makes the unit unknown.
                (Err(_), None) => None,
            };
            if let Some(k) = key {
                at_end.u128(k);
            } else {
                self.lose(OrderReason::NoPlace, held);
            }
            if let Some(log) = &mut self.recording {
                log.push((
                    OrderEvent {
                        kind: Entry::AtEnd,
                        key,
                        declaration: None,
                        before: None,
                        embedded: held,
                        class: None,
                    },
                    Some(d),
                ));
            }
        }
        let incomplete = self.incomplete(rows, emitted);
        self.lose(OrderReason::LocalClasses, retained_in_instances(self.emit) > 1);
        if let Some(r) = self.lost {
            return Err(r.reason());
        }
        let names = ast.decls.fn_def_insts().iter().any(|&(f, _)| takes_a_name(self.emit, f));
        Ok(Positions { at_end, incomplete, names })
    }

    /// The uses of a class that is completed after the use is emitted. The
    /// type of a function that takes or returns it is written another way, a
    /// pointer to it has no size, and so on: every class is written that the
    /// user, or what the user names, names.
    fn incomplete(&mut self, rows: &[Written], emitted: &[Emitted]) -> Stream {
        let ast = self.ast;
        let mut completed: FxHashMap<DeclId, u32> = FxHashMap::default();
        for (i, &d) in (0..).zip(ast.decls.completed_records()) {
            completed.entry(d).or_insert(i);
        }
        let at: FxHashMap<DeclId, usize> =
            rows.iter().enumerate().map(|(i, r)| (r.decl, i)).collect();
        // When the last class of a live row is complete.
        let last = rows
            .iter()
            .filter(|r| r.kind == RowKind::Class)
            .filter_map(|r| completed.get(&ast.definition(r.decl)?).copied())
            .max();
        let places: FxHashMap<DeclId, Place> = emitted.iter().map(|f| (f.first, f.place)).collect();
        let mut uses = Vec::new();
        for user in rows {
            let Some(epoch) = self.epoch_of(user, &places) else {
                self.lose(OrderReason::NoPlace, true);
                continue;
            };
            if last.is_none_or(|l| l < epoch) {
                continue;
            }
            let mut named = user.refs.clone();
            // Preserve the direct references at the front. Shared member
            // initializers need to be visited only once along all paths.
            let mut seen: FxHashSet<_> = named.iter().copied().collect();
            let mut next = 0;
            // An initializer of a member is part of what uses it.
            while let Some(row) = named.get(next).map(|d| at.get(d).map(|&i| &rows[i])) {
                if let Some(row) = row
                    && (next < user.refs.len() || row.kind == RowKind::MemberInit)
                {
                    named.extend(row.refs.iter().copied().filter(|&d| seen.insert(d)));
                }
                next += 1;
            }
            for i in named.iter().filter_map(|d| at.get(d).copied()) {
                let class = &rows[i];
                let late = class.kind == RowKind::Class
                    && ast
                        .definition(class.decl)
                        .and_then(|d| completed.get(&d))
                        .is_some_and(|&c| c >= epoch);
                // Either row without a key makes the unit unknown.
                if late && let (Some(u), Some(c)) = (user.key, class.key) {
                    uses.push((u, c));
                }
            }
        }
        uses.sort_unstable();
        uses.dedup();
        let mut s = Stream::new();
        for (user, class) in uses {
            s.u128(user);
            s.u128(class);
            if let Some(log) = &mut self.recording {
                log.push((
                    OrderEvent {
                        kind: Entry::Completeness,
                        key: Some(user),
                        declaration: None,
                        before: None,
                        embedded: false,
                        class: Some(class),
                    },
                    None,
                ));
            }
        }
        s
    }

    /// How many classes are complete to the code of a row: all of them to
    /// what is emitted on use, after the walk of the unit. `None` when the
    /// place is not known.
    fn epoch_of(&self, row: &Written, places: &FxHashMap<DeclId, Place>) -> Option<u32> {
        let ast = self.ast;
        let emitted = match row.kind {
            RowKind::Function => match places.get(&row.decl) {
                Some(Place::Used | Place::Never) => return Some(u32::MAX),
                Some(Place::Defined | Place::Unsure) | None => {
                    emitted_function(self.emit, row.decl)
                }
            },
            RowKind::Variable => emitted_variable(self.emit, row.decl),
            RowKind::Declared if is_alias(self.emit, row.decl) => Some(row.decl),
            RowKind::Declared | RowKind::MemberInit | RowKind::Class | RowKind::Enumeration => {
                return Some(u32::MAX);
            }
        }?;
        let mut scope = Some(emitted);
        while let Some(d) = scope {
            if let Some(&e) = self.handed.get(&ast.first(d)).or_else(|| self.declared.get(&d)) {
                return Some(e);
            }
            // An instantiation that nothing hands over waits for the end.
            if spec_kind(ast, d) == Some(SpecKind::ImplicitInstantiation) {
                return Some(u32::MAX);
            }
            scope = ast.semantic_parent(d);
        }
        None
    }
}

fn is_class(kind: K) -> bool {
    kind == K::CXXRecord || kind == K::ClassTemplateSpecialization
}

/// Whether the members of `d` are walked with it: a block or a class.
fn is_scope(ast: &Ast, d: DeclId) -> bool {
    let kind = ast.decls.get(d).kind();
    [K::Namespace, K::LinkageSpec, K::Export].contains(&kind)
        || is_class(kind) && spec_kind(ast, d).is_none_or(|k| k == SpecKind::ExplicitSpecialization)
}

fn spec_kind(ast: &Ast, d: DeclId) -> Option<SpecKind> {
    let first = ast.first(d);
    let of_template = ast.spec_info(first).map(|(_, s)| s.kind);
    of_template.or_else(|| ast.member_spec_info(first).map(|(_, m)| m.kind))
}

/// How many entities, at most two, have a local class made by instantiation
/// with a member that is emitted though nothing uses it. Code generation
/// emits those at the end of the unit in the order in which the classes were
/// made (`Cg::emit_remaining_local_inline_defs`), which no declaration shows:
/// a `static_assert` can have made one.
fn retained_in_instances(emission: Emit<'_>) -> usize {
    let ast = emission.ast();
    let kinds = [AttrKind::USED, AttrKind::CONSTRUCTOR, AttrKind::DESTRUCTOR];
    if !kinds.iter().any(|&k| ast.attrs.has_kind(k)) {
        return 0;
    }
    let mut found: Option<Option<DeclId>> = None;
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if !node.kind().is_function()
            || node.has(DeclFlags::INVALID)
            || node.has(DeclFlags::DEPENDENT_CTX)
            || ast.decls.function(d).is_none_or(|f| f.body.is_none())
            || !embedded(ast, d)
            || !emission.retained(d)
            || !in_made_class(ast, d)
        {
            continue;
        }
        let of = holder(emission, d);
        if found.is_some_and(|f| f != of || f.is_none()) {
            return 2;
        }
        found = Some(of);
    }
    usize::from(found.is_some())
}

/// Whether a class around `d` was made by instantiation.
fn in_made_class(ast: &Ast, d: DeclId) -> bool {
    std::iter::successors(ast.semantic_parent(d), |&p| ast.semantic_parent(p))
        .any(|p| is_class(ast.decls.get(p).kind()) && ast.instantiated_from(p).is_some())
}

/// `Cg::reserve_eager_function_name`.
fn takes_a_name(emit: Emit<'_>, f: DeclId) -> bool {
    let ast = emit.ast();
    let node = ast.decls.get(f);
    node.kind().is_function()
        && !node.has(DeclFlags::INVALID)
        && !node.has(DeclFlags::DEPENDENT_CTX)
        && ast
            .decls
            .function(f)
            .is_some_and(|x| x.spec.constexpr_kind() == ConstexprKind::Constexpr)
        && emit.fn_internal(f)
}

/// The top-level declaration each member of the unit is in, by the index of
/// its end, and how many classes are complete there (`Cg::member_ends`,
/// `Cg::member_epochs`). Several members can share one, and what is added
/// after the last belongs to none.
fn top_level(ast: &Ast, members: &[DeclId]) -> Vec<(usize, u32)> {
    let mut at: FxHashMap<DeclId, (usize, u32)> = FxHashMap::default();
    let ends = ast.decls.top_level_ends();
    for (k, &(last, epoch)) in ends.iter().enumerate() {
        if let Some(l) = last {
            at.entry(l).or_insert((k, epoch));
        }
    }
    let mut cur = (ends.len(), u32::MAX);
    let mut out: Vec<_> = members
        .iter()
        .rev()
        .map(|d| {
            cur = at.get(d).copied().unwrap_or(cur);
            cur
        })
        .collect();
    out.reverse();
    out
}
