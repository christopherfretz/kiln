//! Which rows are live: what the unit emits, and what the rows of that
//! refer to. And the order in which the unit starts its variables.

use kiln_abi::emission::{EarlyLocalClass, Emission, Unknown, early_local_class};
use kiln_abi::startup::{
    CtorDtorFunction, ctor_dtor_functions, runs_code_at_start, start_sequence,
};
use kiln_ast::consts::{ConstValue, Scalar};
use kiln_ast::decl::{DeclFlags, DeclKind as K};
use kiln_ast::stmt::IfKind;
use kiln_ast::types::TypeView;
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::class::named_class;
use super::local::{embedded, holder};
use super::names::Names;
use super::queries::Queries;
use super::rows::{core_only, is_pattern, is_predeclared_tag, row_key, row_kind};
use super::stream::{Stream, Walker, fact, tag};
use super::{RowKind, RowState, UnknownReason};

/// The rows of a unit in the order they are reached.
pub(super) struct Live {
    /// The entities that have a row of their own, in declaration order.
    all: Vec<(DeclId, RowKind)>,
    kinds: FxHashMap<DeclId, RowKind>,
    /// Reached, and written unless still in `queue`.
    reached: FxHashSet<DeclId>,
    queue: Vec<DeclId>,
    /// What has no row and the unit emits, or names, without a use, by first
    /// declaration.
    pub(super) forced: Vec<DeclId>,
}

impl Live {
    /// The roots: what the unit emits whether or not something uses it, as
    /// `kiln_abi` answers for code generation, and what that answer leaves
    /// open. What is written inside another definition stands for the row
    /// expected to hold it.
    pub(super) fn new(queries: &Queries<'_>) -> Self {
        let ast = queries.ast();
        let all: Vec<(DeclId, RowKind)> = ast
            .decls
            .ids()
            .filter(|&d| d == ast.first(d) && !is_predeclared_tag(ast, d))
            .filter_map(|d| Some((d, row_kind(queries.emit, d)?)))
            .collect();
        let kinds = all.iter().copied().collect();
        let forced =
            ast.decls.ids().filter(|&d| is_forced(queries, d)).map(|d| ast.first(d)).collect();
        let mut live =
            Self { all, kinds, reached: FxHashSet::default(), queue: Vec::new(), forced };
        let handed_over = ast.handed_over_vars();
        let roots: Vec<DeclId> = live
            .all
            .iter()
            .filter(|&&(d, kind)| is_root(queries, d, kind, &handed_over))
            .map(|&(d, _)| d)
            .chain(ast.decls.ids().filter(|&d| is_declared_root(queries, d)))
            .chain(live.forced.iter().filter_map(|&d| holder(queries.emit, d)))
            .collect();
        live.reach(&roots);
        live
    }

    /// The next row to write.
    pub(super) fn next(&mut self) -> Option<(DeclId, RowKind)> {
        let d = self.queue.pop()?;
        Some((d, self.kinds.get(&d).copied().unwrap_or(RowKind::Declared)))
    }

    /// Entities a live row refers to, by first declaration.
    pub(super) fn reach(&mut self, refs: &[DeclId]) {
        for &d in refs {
            if self.reached.insert(d) {
                self.queue.push(d);
            }
        }
    }

    /// The rows that nothing reached.
    pub(super) fn rest(self) -> Vec<(DeclId, RowKind)> {
        let Self { all, kinds: _, reached, queue: _, forced: _ } = self;
        all.into_iter().filter(|(d, _)| !reached.contains(d)).collect()
    }
}

/// Whether the unit emits function `d` whether or not something uses it,
/// or emission leaves that open. An invalid declaration is a candidate that
/// a failed substitution left: overload resolution dropped it, so it has no
/// code and no valid use names it.
fn emits_function(queries: &Queries<'_>, d: DeclId) -> bool {
    match queries.emit.function(d) {
        Emission::Always(_)
        | Emission::Unknown(
            Unknown::NoTemplateLink
            | Unknown::Attribute
            | Unknown::Module
            | Unknown::AnonymousSubobject,
        ) => true,
        Emission::Unknown(Unknown::Invalid)
        | Emission::OnUse(_)
        | Emission::Elsewhere(_)
        | Emission::NoSymbol(_) => false,
    }
}

/// Whether the unit emits the vtable of class `d` whether or not something
/// uses it, or emission leaves that open.
fn emits_vtable(queries: &Queries<'_>, d: DeclId) -> bool {
    match queries.emit.class(d) {
        Emission::Always(_)
        | Emission::Unknown(
            Unknown::Invalid
            | Unknown::NoTemplateLink
            | Unknown::Attribute
            | Unknown::Module
            | Unknown::AnonymousSubobject,
        ) => true,
        Emission::OnUse(_) | Emission::Elsewhere(_) | Emission::NoSymbol(_) => false,
    }
}

fn is_root(
    queries: &Queries<'_>,
    d: DeclId,
    kind: RowKind,
    handed_over: &FxHashSet<DeclId>,
) -> bool {
    let ast = queries.ast();
    let em = queries.emit;
    match kind {
        RowKind::Function => emits_function(queries, d),
        RowKind::Class => emits_vtable(queries, d),
        // Code generation emits every alias at namespace scope, an unused
        // one with internal linkage too.
        RowKind::Variable if ast.alias_definition(d).is_some() => true,
        RowKind::Variable => {
            let runs = |d: DeclId| runs_code_at_start(em, d, queries.dtors);
            // The declaration that is emitted: any of them can be the one
            // that is not discardable.
            ast.redecls_of(d).any(|r| {
                let declares =
                    ast.decls.var(r).is_none_or(|v| v.init.is_none()) && !ast.is_var_definition(r);
                !declares
                    && (!em.discardable_var(r)
                        || em.var_must_emit(r, handed_over, &|d| runs(d).init, &|d| runs(d).dtor))
            })
        }
        // Emitted where they are used.
        RowKind::MemberInit | RowKind::Enumeration | RowKind::Declared => false,
    }
}

/// A function without a body can have code of its own: the resolver of a
/// `cpu_dispatch` declaration. Emission answers for it as for a definition.
/// A `weakref` is emitted where it is used.
fn is_declared_root(queries: &Queries<'_>, d: DeclId) -> bool {
    row_kind(queries.emit, d).is_none()
        && !embedded(queries.ast(), d)
        && emits_without_row(queries, d)
}

/// Whether `d`, which is written inside another definition, is a function
/// the unit emits whether or not something uses it, or a class for which code
/// generation does something before any use: it emits the vtable or, for its
/// attribute, a member, or it takes the symbol name of one.
fn is_forced(queries: &Queries<'_>, d: DeclId) -> bool {
    let ast = queries.ast();
    // Of a class in a module purview code generation emits the members that
    // are not inline and the vtable, which emission answers for one by one.
    // One that has neither has no code.
    let EarlyLocalClass { module_members: _, inline_members } = early_local_class(ast, d);
    // An invalid class has no code. A substitution that fails, or one that
    // only looks for the packs of an expansion, leaves such a closure behind,
    // and no row writes it.
    let is_class = || {
        let node = ast.decls.get(d);
        d == ast.first(d) && node.kind() == K::CXXRecord && !node.has(DeclFlags::INVALID)
    };
    // The definition of the class can be a later declaration.
    (inline_members || emits_without_row(queries, d) || is_class() && emits_vtable(queries, d))
        && embedded(ast, d)
}

fn emits_without_row(queries: &Queries<'_>, d: DeclId) -> bool {
    let ast = queries.ast();
    d == ast.first(d)
        && ast.decls.function(d).is_some()
        && ast.weakref_target(d).is_none()
        && ast.redecls_of(d).any(|r| !is_pattern(ast, r))
        && emits_function(queries, d)
}

/// The variables that need code at the start of the program, by row key and
/// group, in the order the unit starts them. Then the functions with a
/// `constructor` or `destructor` attribute and their priorities, in the
/// order they are defined, which is the order they run in only if each is
/// emitted at its definition.
pub(super) fn init_order(queries: &Queries<'_>, names: &mut Names<'_>) -> RowState {
    let ast = queries.ast();
    let em = queries.emit;
    let sequence = start_sequence(em, queries.dtors);
    let mut s = Stream::new();
    s.byte(tag::LIST);
    s.u64(sequence.len() as u64);
    for (d, phase) in sequence {
        match row_key(names, RowKind::Variable, d) {
            Ok(k) => s.u128(k),
            Err(r) => {
                return RowState::Unknown(UnknownReason::RefersToUnkeyable(ast.first(d), r));
            }
        }
        s.text(format!("{phase:?}").as_bytes());
    }
    let functions = ctor_dtor_functions(em);
    s.byte(tag::LIST);
    s.u64(functions.len() as u64);
    for f in functions {
        let CtorDtorFunction { decl, constructor, destructor, at_definition } = f;
        // Its place can be that of the first use, which is in no row.
        if !at_definition {
            return RowState::Unknown(fact(
                "constructor or destructor function not emitted at its definition",
            ));
        }
        let first = ast.first(decl);
        match row_key(names, RowKind::Function, first) {
            Ok(k) => s.u128(k),
            Err(r) => return RowState::Unknown(UnknownReason::RefersToUnkeyable(first, r)),
        }
        for priority in [constructor, destructor] {
            match priority {
                Some(p) => {
                    s.byte(tag::WORD);
                    s.u32(p);
                }
                None => s.byte(tag::NONE),
            }
        }
    }
    RowState::Digest(core_only(&s))
}

impl Walker<'_, '_> {
    /// The classes and enumerations `q` names through pointers, references,
    /// arrays, function types and the like are live: what is done with a
    /// value of the type can depend on what they hold.
    pub(super) fn reach_type(&mut self, q: QualType) {
        let ast = self.ast;
        let types = &ast.types;
        let mut stack = vec![types.canonical(q)];
        while let Some(q) = stack.pop() {
            // The same type again adds nothing.
            if !self.reached_types.insert((q, self.is_discarded())) {
                continue;
            }
            let view = types.canonical_view(q);
            if let TypeView::Record(d) | TypeView::Enum(d) = view {
                let d = named_class(ast, d);
                if !is_predeclared_tag(ast, d) {
                    self.reach(d);
                }
            } else if let Some(p) = types.proto(q) {
                stack.extend(types.params(p).iter().map(|&t| types.canonical(t)));
                stack.push(types.canonical(p.ret()));
            } else if let TypeView::MemberPointer { pointee, class } = view {
                stack.extend([pointee, QualType::unqual(class)].map(|t| types.canonical(t)));
            } else if let TypeView::Atomic(inner) = view {
                stack.push(types.canonical(inner));
            } else if let Some(inner) = types.pointee(q).or_else(|| types.element(q)) {
                stack.push(types.canonical(inner));
            }
        }
    }

    /// The class of the member function `d` is live, unless `d` is static:
    /// `this` points to an object of it, a constructor and a destructor
    /// store its vtables, and a virtual call reads one.
    pub(super) fn reach_owner(&mut self, d: DeclId) {
        let ast = self.ast;
        let first = ast.first(d);
        let node = ast.decls.get(first);
        let is_member = node.kind().is_function() && node.kind() != K::Function;
        if !is_member || ast.is_static_member_kind(first) {
            return;
        }
        if let Some(class) = node.ctx().filter(|&c| ast.decls.record(c).is_some()) {
            self.reach(named_class(ast, class));
        }
    }

    /// The class of field `d` is live, and so is the field's initializer:
    /// what names a field can be what runs it.
    pub(super) fn reach_field(&mut self, d: DeclId) {
        let ast = self.ast;
        if let Some(class) = ast.decls.get(d).ctx().filter(|&c| ast.decls.record(c).is_some()) {
            self.reach(named_class(ast, class));
        }
        if ast.decls.field(d).is_some_and(|f| f.init.is_some()) {
            self.reach(d);
        }
    }

    /// Which branch of the `if constexpr` statement `s` is emitted, by its
    /// stored condition. Code generation walks both branches of any other
    /// `if`, or the evaluator can run the one it does not walk.
    pub(super) fn taken_branch(&self, s: StmtId, cond: Option<ExprId>) -> Option<bool> {
        match self.ast.stmts.if_kind(s) {
            IfKind::Constexpr => {}
            IfKind::Ordinary | IfKind::Consteval | IfKind::NotConsteval => return None,
        }
        let e = cond?;
        if self.ast.exprs.get(e).kind() != kiln_ast::expr::ExprKind::ConstantExpr {
            return None;
        }
        self.truth(self.ast.exprs.constant_value(e)?)
    }

    fn truth(&self, v: ConstValueId) -> Option<bool> {
        match self.ast.consts.get(v) {
            ConstValue::Scalar(Scalar::Bool { ty: _, value }) => Some(value),
            ConstValue::Scalar(Scalar::Int { ty: _, signed: _, bits }) => {
                Some(bits.words().iter().any(|&w| w != 0))
            }
            ConstValue::Scalar(
                Scalar::Float { ty: _, kind: _, bits: _ }
                | Scalar::Null { ty: _, kind: _ }
                | Scalar::Pointer { ty: _, base: _, offset: _, designated: _, past: _, unions: _ }
                | Scalar::MemberPtr { ty: _, member: _, kind: _, derived: _, path: _ }
                | Scalar::Reflection { ty: _, id: _, alignment: _ },
            )
            | ConstValue::Aggregate(_) => None,
        }
    }
}
