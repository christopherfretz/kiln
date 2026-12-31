//! The rows of a unit: which entities have one, and what a function row
//! holds beside the walk over the body.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use kiln_abi::emission::{Emission, Emit};
use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::decl::{
    ConstexprKind, CtorInit, CtorInitKind, DeclFlags, DeclKind as K, EnumData, FieldData, FnSpec,
    FunctionData,
};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::StringLitId;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::ExcSpec;
use kiln_ast::types::NoexceptValue;
use kiln_ast::{Ast, AttrId, DeclId, QualType};
use kiln_source::SourceManager;

use super::class::named_class;
use super::cover::{Cover, Written as Recorded};
use super::live::{Live, init_order};
use super::local::{embedded, holder, in_function};
use super::masks::Sites;
use super::names::{Names, sorted};
use super::order::{Emitted, Place, order};
use super::queries::Queries;
use super::sequence::sequence;
use super::stream::{SideIndex, Stream, Walker, Work, Written, fact, id, tag};
use super::{
    Digest, NoRowStream, Order, OutcomeConfig, OutcomeMap, Row, RowKind, RowState, SCHEME,
    UnitOutcome, UnknownReason,
};
use crate::UnkeyableReason;

/// The outcome of one unit, and what its live rows recorded.
pub(super) fn unit(
    ast: &Ast,
    sm: &SourceManager,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
) -> (UnitOutcome, Cover, u64) {
    record_unit(ast, sm, cfg, map, &[], None)
}

pub(super) fn record_unit(
    ast: &Ast,
    sm: &SourceManager,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
    pragmas: &[crate::OrderedPragmaEvent],
    recording: Option<&mut super::events::Recording>,
) -> (UnitOutcome, Cover, u64) {
    let unknown = unit_unknown(ast, cfg, map);
    let mut out = UnitOutcome {
        scheme: SCHEME,
        config: config(ast, cfg),
        unknown,
        // Written below, unless the whole unit is unknown.
        unit: RowState::Unknown(unknown.unwrap_or(UnknownReason::ErrorNode)),
        rows: BTreeMap::new(),
        unkeyed: Vec::new(),
        entities: BTreeMap::new(),
        init_order: RowState::Digest(core_only(&Stream::new())),
        order: Order {
            sequence: RowState::Digest(core_only(&Stream::new())),
            effects: RowState::Digest(core_only(&Stream::new())),
        },
    };
    let mut cover = Cover::default();
    if out.unknown.is_some() {
        return (out, cover, 0);
    }
    let queries = Queries::new(ast, cfg);
    let mut names = Names::new(ast, &queries, map, Sites::new(ast, sm, cfg));
    // The driver also writes ordered pragma targets that attached no attribute.
    for pragma in pragmas {
        match pragma.kind {
            crate::OrderedPragmaKind::Weak | crate::OrderedPragmaKind::RedefineExtname => {
                for target in &pragma.targets {
                    names.note_symbol(target.as_bytes());
                }
            }
            crate::OrderedPragmaKind::Unused => {}
        }
    }
    let items = unit_items(&queries, &mut names, cfg);
    let mut emitted = Vec::new();
    // What the keys of the items name is no row's, but their symbol names
    // follow from the entities it depends on.
    let (_, depends) = split_named(ast, names.take_named());
    // A row is written when a root or a live row first leads to it: what
    // the unit's code cannot depend on is only listed.
    let mut live = Live::new(&queries);
    live.reach(&depends);
    while let Some((d, kind)) = live.next() {
        let mut w = Walker::new(&queries, &mut names, d);
        let written = write(&mut w, kind, d);
        let mut refs = std::mem::take(&mut w.refs);
        let defined = sorted(std::mem::take(&mut w.defined));
        let state = match written {
            Ok(()) => RowState::Digest(w.digest()),
            Err(r) => RowState::Unknown(r),
        };
        let key = add(&mut out, &mut names, Row { kind, decl: d, live: true, state });
        let has_digest = match state {
            RowState::Digest(_) => true,
            RowState::Unknown(_) | RowState::NotLive => false,
        };
        if kind == RowKind::Function
            && has_digest
            && let Some(key) = key
            // An alias has a row but no body that could infer nounwind.
            && let Some(def) = queries.emit.fn_body(d)
        {
            let place = Place::of(queries.emit, d);
            let nothrow = ast.decls.get(d).ty().is_some_and(|t| does_not_throw(ast, t));
            emitted.push(Emitted { first: d, def, key, refs: refs.clone(), place, nothrow });
        }
        // The key of the row holds values as its stream does.
        let (local, depends) = split_named(ast, names.take_named());
        refs.extend(depends);
        live.reach(&refs);
        // The key of the row names local types as its stream does. The row
        // depends on what holds their definitions, seen or discarded. An
        // instantiated member names its pattern, too: that has no code, and
        // no row holds it.
        let is_owed = |e: &DeclId| {
            defined.binary_search_by_key(&e.index(), |d| d.index()).is_err() && !is_pattern(ast, *e)
        };
        let owed: Box<[DeclId]> = local.into_iter().filter(is_owed).collect();
        for &e in &owed {
            live.reach(holder(queries.emit, e).as_slice());
        }
        cover.add(Recorded { decl: d, kind, key, refs, defined, named: owed });
    }
    let forced = std::mem::take(&mut live.forced);
    for (d, kind) in live.rest() {
        let state = RowState::NotLive;
        add(&mut out, &mut names, Row { kind, decl: d, live: false, state });
    }
    let (sequence, positions) =
        sequence(queries.emit, &mut names, cover.rows(), &emitted, recording);
    let effects = positions.and_then(|p| order(queries.emit, &emitted, cover.rows(), &p));
    out.order = Order { sequence, effects: state(effects) };
    cover.reconcile(queries.emit, &forced, &mut out);
    out.unit = state(items);
    out.init_order = init_order(&queries, &mut names);
    if let Some(r) = names.rejected {
        out.unknown = Some(UnknownReason::MapRejected(r));
        out.unit = RowState::Unknown(UnknownReason::MapRejected(r));
        out.order = Order { sequence: out.unit, effects: out.unit };
        out.rows.clear();
        out.unkeyed.clear();
        cover = Cover::default();
    }
    let steps = names.type_steps() + queries.visibility.type_steps();
    (out, cover, steps)
}

/// The local types that keys name, and the entities with a row of their own
/// that they depend on (`Ordinals::depend`). A pattern has no row.
fn split_named(ast: &Ast, named: Box<[DeclId]>) -> (Vec<DeclId>, Vec<DeclId>) {
    let (local, mut depends): (Vec<_>, Vec<_>) = named.into_iter().partition(|&d| embedded(ast, d));
    depends.retain(|&d| !is_pattern(ast, d));
    (local, depends)
}

fn state(written: Result<Stream, UnknownReason>) -> RowState {
    match written {
        Ok(s) => RowState::Digest(core_only(&s)),
        Err(r) => RowState::Unknown(r),
    }
}

fn add(out: &mut UnitOutcome, names: &mut Names<'_>, mut row: Row) -> Option<u128> {
    let key = match row_key(names, row.kind, row.decl) {
        Ok(k) => k,
        Err(r) => {
            row.state = RowState::Unknown(UnknownReason::Unkeyable(r));
            out.unkeyed.push(row);
            return None;
        }
    };
    match out.rows.entry(key) {
        Entry::Vacant(e) => {
            e.insert(row);
        }
        Entry::Occupied(mut e) => {
            let first = e.get_mut();
            first.live |= row.live;
            first.state = RowState::Unknown(UnknownReason::DuplicateKey);
        }
    }
    Some(key)
}

/// The key of a row.
pub(super) fn row_key(
    names: &mut Names<'_>,
    kind: RowKind,
    d: DeclId,
) -> Result<u128, UnkeyableReason> {
    let k = names.decl_key(d)?;
    let mut s = Stream::new();
    s.byte(kind as u8);
    s.u128(k);
    Ok(s.finish())
}

/// A digest without masked sites.
pub(super) const fn core_only(s: &Stream) -> Digest {
    Digest { core: s.finish(), position: 0, name_text: 0, spelled_text: 0 }
}

/// Writes the row of `d`.
fn write(w: &mut Walker<'_, '_>, kind: RowKind, d: DeclId) -> Written {
    let k = w.ast.decls.get(d).kind();
    if k.is_function() || matches!(k, K::Var | K::VarTemplateSpecialization) {
        w.names.check_identifier(d)?;
    }
    let written = match kind {
        RowKind::Function => w.function(d),
        RowKind::Variable => w.variable_row(d),
        RowKind::MemberInit => w.member_init_row(d),
        RowKind::Class => w.class_row(d),
        RowKind::Enumeration => w.enumeration_row(d),
        RowKind::Declared => w.declared_row(d),
    };
    written.and_then(|()| w.check_definitions())
}

/// The side index of the row `key`, walked again. A row that is not live
/// has one too.
pub(super) fn stream(
    ast: &Ast,
    sm: &SourceManager,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
    key: u128,
) -> Result<SideIndex, NoRowStream> {
    if let Some(r) = unit_unknown(ast, cfg, map) {
        return Err(NoRowStream::Unknown(r));
    }
    let queries = Queries::new(ast, cfg);
    let mut names = Names::new(ast, &queries, map, Sites::new(ast, sm, cfg));
    let firsts = || ast.decls.ids().filter(|&d| d == ast.first(d) && !is_predeclared_tag(ast, d));
    let mut found: Vec<(RowKind, DeclId)> = firsts()
        .filter_map(|d| Some((row_kind(queries.emit, d)?, d)))
        .filter(|&(kind, d)| row_key(&mut names, kind, d) == Ok(key))
        .collect();
    if let Some(r) = names.rejected {
        return Err(NoRowStream::Unknown(UnknownReason::MapRejected(r)));
    }
    if found.is_empty() {
        // An entity that has no row of its own and that a live row names.
        found = firsts()
            .filter(|&d| row_kind(queries.emit, d).is_none())
            .map(|d| (RowKind::Declared, d))
            .filter(|&(kind, d)| row_key(&mut names, kind, d) == Ok(key))
            .collect();
    }
    let mut found = found.into_iter();
    let Some((kind, d)) = found.next() else { return Err(NoRowStream::NoRow) };
    if found.next().is_some() {
        return Err(NoRowStream::Unknown(UnknownReason::DuplicateKey));
    }
    let mut w = Walker::new(&queries, &mut names, d).indexed();
    write(&mut w, kind, d).map_err(NoRowStream::Unknown)?;
    let side = w.out.into_side();
    // Whether another row holds what this one names is known only after all
    // of them.
    match unit(ast, sm, cfg, map).0.rows.get(&key).map(|r| r.state) {
        Some(RowState::Unknown(r)) => Err(NoRowStream::Unknown(r)),
        Some(RowState::Digest(_) | RowState::NotLive) | None => Ok(side),
    }
}

/// The settings the [`Ast`] holds. The rest of the command line and the
/// target are the caller's.
fn config(ast: &Ast, cfg: OutcomeConfig) -> u128 {
    let OutcomeConfig {
        literal_table,
        // With it the unit has no rows.
        node_places: _,
        ordered_pragmas,
        visibility,
        emission,
        static_destructors,
    } = cfg;
    let mut s = Stream::new();
    s.bytes(&[u8::from(literal_table), u8::from(ordered_pragmas)]);
    s.text(format!("{visibility:?} {emission:?} {static_destructors:?}").as_bytes());
    s.bytes(&[u8::from(ast.freestanding), ast.contract_semantic as u8]);
    s.finish()
}

fn unit_unknown(ast: &Ast, cfg: OutcomeConfig, map: OutcomeMap<'_>) -> Option<UnknownReason> {
    if cfg.node_places {
        return Some(UnknownReason::NodePlaces);
    }
    if ast.lang_c {
        return Some(UnknownReason::CMode);
    }
    if ast.modules.units.len() > 1 || ast.modules.units.iter().any(|u| !u.imports.is_empty()) {
        return Some(UnknownReason::UnitImportsModule);
    }
    let rename = match map {
        OutcomeMap::Identity => return None,
        OutcomeMap::Namespace(r) => r,
        OutcomeMap::Move(m) => m.rename(),
    };
    [rename.from, rename.to]
        .iter()
        .any(|path| path.first() == Some(&"std"))
        .then_some(UnknownReason::ReservedNamespace)
}

/// The items of the unit that no row describes: file-scope `asm`, the
/// symbols that an attribute gives a declaration, what the pragmas that
/// name a symbol did, and `#pragma comment(lib)`, each in the order of the
/// unit.
fn unit_items(
    queries: &Queries<'_>,
    names: &mut Names<'_>,
    cfg: OutcomeConfig,
) -> Result<Stream, UnknownReason> {
    let ast = queries.ast();
    let mut s = Stream::new();
    for d in ast.decls.ids() {
        unit_item(queries, names, d, &mut s)?;
    }
    for &lib in &ast.dependent_libraries {
        s.byte(tag::UNIT_LIBRARY);
        literal(&mut s, ast, lib);
    }
    if !cfg.ordered_pragmas && ast.attrs.has_silent_pragma() {
        return Err(fact("pragma that changed no declaration"));
    }
    Ok(s)
}

/// What the declaration `d` adds to [`unit_items`].
fn unit_item(queries: &Queries<'_>, names: &mut Names<'_>, d: DeclId, s: &mut Stream) -> Written {
    let ast = queries.ast();
    let kind = ast.decls.get(d).kind();
    if kind == K::FileScopeAsm {
        let text = ast
            .file_scope_asm_string(d)
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::StringLiteral)
            .ok_or(UnknownReason::ErrorNode)?;
        // As for statement assembly, no attempt to parse symbol references.
        names.numbering_observable = true;
        s.byte(tag::UNIT_ASM);
        let lit = ast.exprs.string_lit(text);
        names.check_asm_text(ast.strings.bytes(lit))?;
        literal(s, ast, lit);
        return Ok(());
    }
    let entity = |names: &mut Names<'_>| {
        names.check_identifier(d)?;
        names.decl_key(d).map_err(|r| UnknownReason::RefersToUnkeyable(d, r))
    };
    // An `alias` or `ifunc` makes a symbol without a definition. The row of
    // its entity holds the target by reference. A `weakref` makes none.
    if d == ast.first(d)
        && row_kind(queries.emit, d).is_none()
        && let Some((is_ifunc, target)) = ast.alias_definition(d)
        && !is_pattern(ast, d)
    {
        // The mangled name of a moved entity is another one after the edit:
        // equal strings are then no equal targets.
        names.check_asm_text(ast.strings.bytes(target))?;
        s.byte(tag::UNIT_ALIAS);
        s.u128(entity(names)?);
        s.byte(u8::from(is_ifunc));
        literal(s, ast, target);
        queries.value_visibility(&declarations(ast, d), s);
        queries.definition_visibility(d, s);
    }
    for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
        // Location: the pragma's.
        let AttrNode { kind, syntax, flags, loc: _, a, b: _ } = *ast.attrs.get(a);
        // One copied from an earlier declaration is read there.
        if syntax != AttrSyntax::Pragma || flags & AttrNode::INHERITED != 0 {
            continue;
        }
        // The declaration a `#pragma weak` or `#pragma redefine_extname`
        // changed need not have a row. Other pragmas give attributes only
        // to what follows them, as if written there.
        let label = kind == AttrKind::ASM_LABEL;
        if label || kind == AttrKind::WEAK {
            // For `weak alias = target` the declaration names the alias.
            // Its ALIAS attribute holds the target.
            s.byte(tag::UNIT_PRAGMA);
            s.u128(entity(names)?);
            s.u32(u32::from(kind.0));
            if label {
                let text = id(a)?;
                names.check_asm_text(ast.strings.bytes(text))?;
                literal(s, ast, text);
            }
        }
    }
    Ok(())
}

fn literal(s: &mut Stream, ast: &Ast, text: StringLitId) {
    let (encoding, bytes) = ast.strings.get(text);
    s.byte(encoding as u8);
    s.text(bytes);
}

/// Whether the definition of `d` is one the compiler itself predeclares
/// for the target: implicit, and at no place in the source. `va_list`'s
/// class is one, in a scope and with a name that depend on the target.
pub(super) fn is_predeclared_tag(ast: &Ast, d: DeclId) -> bool {
    ast.definition(d).is_some_and(|def| {
        let n = ast.decls.get(def);
        (ast.decls.record(def).is_some() || n.kind() == K::Enum)
            && n.flags().contains(DeclFlags::IMPLICIT)
            && !n.loc().is_valid()
    })
}

/// Whether the definition `at` is a template's pattern or inside one.
///
/// A friend that a class template defines has no pattern link, and neither
/// has what is in its body: the function says that it stands in a dependent
/// context. So does the closure of a lambda in the initializer of a variable
/// template or in a default argument of a function template: its context is
/// the namespace or class around the template. An instantiated closure does
/// not say so.
pub(super) fn is_pattern(ast: &Ast, at: DeclId) -> bool {
    let mut scope = Some(at);
    while let Some(d) = scope {
        let n = ast.decls.get(d);
        if n.flags().contains(DeclFlags::DEPENDENT_CTX)
            && (n.kind().is_function() || ast.closure_lambda(d).is_some())
        {
            return true;
        }
        scope = n.ctx();
    }
    kiln_abi::odr::is_templated(ast, at)
}

/// An alias has a function row even without a body. A bodyless
/// `cpu_dispatch` resolver is a declared root.
pub(super) fn emitted_function(emit: Emit<'_>, d: DeclId) -> Option<DeclId> {
    let ast = emit.ast();
    emit.fn_body(d).or_else(|| {
        ast.alias_definition(d)?;
        Some(ast.definition(d).unwrap_or(d))
    })
}

/// Whether a declaration of function or variable `d` has the attribute.
pub(super) fn has_attr(emit: Emit<'_>, d: DeclId, kind: AttrKind) -> bool {
    emit.ast().attrs.has_kind(kind) && emit.has_fn_attr(d, kind)
}

pub(super) fn is_alias(emit: Emit<'_>, d: DeclId) -> bool {
    [AttrKind::ALIAS, AttrKind::IFUNC].into_iter().any(|k| has_attr(emit, d, k))
}

/// The declaration that makes code generation emit variable `d`: a
/// definition, with or without an initializer (`emit_global_var`), an
/// instantiation of a variable template (`instantiated_var_def`,
/// `emit_explicit_inst_var`), or the initializer in the class of a constant
/// member that is defined elsewhere, which a use can fold.
pub(super) fn emitted_variable(emit: Emit<'_>, d: DeclId) -> Option<DeclId> {
    let ast = emit.ast();
    ast.redecls_of(d).find(|&r| {
        // Without this an instantiation that is only declared would have the
        // declared row, which holds the same facts: a change that defines it
        // would read as one row removed and one added.
        let instantiated = ast.spec_info(r).is_some_and(|(_, s)| {
            s.kind == SpecKind::ImplicitInstantiation
                || s.kind == SpecKind::ExplicitInstantiationDefinition
        });
        let initialized = ast.decls.var(r).is_some_and(|v| v.init.is_some());
        !in_function(ast, r)
            && !is_pattern(ast, r)
            && (ast.is_var_definition(r) || instantiated || initialized || is_alias(emit, r))
    })
}

/// The kind of the row entity `d` (a first declaration) has: `None` for a
/// declaration that defines nothing, a pattern, and what is written inside
/// another row. All declarations of `d` decide it: the first can be one in
/// a block.
pub(super) fn row_kind(emit: Emit<'_>, d: DeclId) -> Option<RowKind> {
    let ast = emit.ast();
    if embedded(ast, d) {
        return None;
    }
    let (kind, at) = match ast.decls.get(d).kind() {
        K::Function | K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
            (RowKind::Function, emitted_function(emit, d)?)
        }
        K::CXXRecord | K::ClassTemplateSpecialization => {
            let def = ast.definition(d)?;
            // Its fields are in the row of the class it is in.
            if ast.is_anonymous_record(d) && named_class(ast, d) != d {
                return None;
            }
            (RowKind::Class, def)
        }
        // One with a fixed underlying type is complete without a `}`.
        K::Enum => {
            let EnumData { redecl: _, members: _, int_type, promotion_type: _, flags: _, templ: _ } =
                *ast.decls.enumeration(d)?;
            (RowKind::Enumeration, ast.definition(d).or(int_type.map(|_| d))?)
        }
        K::Field => {
            let FieldData { bit_width: _, init, flags: _ } = *ast.decls.field(d)?;
            init?;
            (RowKind::MemberInit, d)
        }
        K::Var | K::VarTemplateSpecialization => (RowKind::Variable, emitted_variable(emit, d)?),
        K::TranslationUnit
        | K::Namespace
        | K::NamespaceAlias
        | K::LinkageSpec
        | K::Export
        | K::Empty
        | K::FileScopeAsm
        | K::UsingDirective
        | K::Using
        | K::UsingEnum
        | K::UsingShadow
        | K::ConstructorUsingShadow
        | K::UsingPack
        | K::UnresolvedUsingValue
        | K::UnresolvedUsingTypename
        | K::UnresolvedUsingIfExists
        | K::Typedef
        | K::TypeAlias
        | K::EnumConstant
        | K::ClassTemplatePartialSpecialization
        | K::IndirectField
        | K::AccessSpec
        | K::Friend
        | K::FriendTemplate
        | K::CXXDeductionGuide
        | K::ParmVar
        | K::ImplicitParam
        | K::Binding
        | K::VarTemplatePartialSpecialization
        | K::ClassTemplate
        | K::FunctionTemplate
        | K::VarTemplate
        | K::TypeAliasTemplate
        | K::Concept
        | K::BuiltinTemplate
        | K::TemplateTypeParm
        | K::NonTypeTemplateParm
        | K::TemplateTemplateParm
        | K::ImplicitConceptSpecialization
        | K::RequiresExprBody
        | K::LifetimeExtendedTemporary
        | K::TemplateParamObject
        | K::StaticAssert
        | K::Label
        | K::ContractResultName
        | K::ConstevalBlock => return None,
    };
    (!is_pattern(ast, at)).then_some(kind)
}

/// The attributes that code generation takes from the pattern of an
/// instantiation when the instantiation has none (`Ast::inherited_attr`).
const PATTERN_ATTRS: [AttrKind; 5] = [
    AttrKind::RETURNS_TWICE,
    AttrKind::ERROR,
    AttrKind::USED,
    AttrKind::RETAIN,
    AttrKind::CODE_MODEL,
];

impl Walker<'_, '_> {
    /// The row of the function whose first declaration is `d`.
    fn function(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let queries = self.queries;
        let Some(def) = emitted_function(queries.emit, d) else {
            return Err(fact("function emitted without a body"));
        };
        let Some(f) = ast.decls.function(def) else { return Err(UnknownReason::ErrorNode) };
        // Identity: the redeclaration link and the template link's target.
        // How the specialization came to be is written by `origin`.
        let FunctionData { redecl: _, params, body, spec, templ: _ } = *f;
        let node = ast.decls.get(def);
        self.reach_owner(d);
        self.out.bytes(&[tag::FUNCTION, node.kind() as u8]);
        self.function_type(node.ty())?;
        // Other declarations supply the inline facts below.
        self.out.u32(meaning(spec).with_inline(false).with_implicit_inline(false).bits());
        let chain = self.declarations(def);
        queries.value_visibility(&chain, &mut self.out);
        queries.definition_visibility(def, &mut self.out);
        // Strong, weak or on use: how a template's instantiation came to be
        // and what every declaration says of `inline` decide it.
        let emission = queries.emit.function(d);
        self.out.text(format!("{emission:?}").as_bytes());
        match emission {
            Emission::Always(_) | Emission::OnUse(_) => {}
            Emission::Elsewhere(_) | Emission::NoSymbol(_) | Emission::Unknown(_) => {
                queries.undefined_visibility(&chain)?;
            }
        }
        self.origin(d);
        self.linkage_name(d)?;
        self.other_declarations(d, def)?;
        self.library_identity(&chain)?;
        self.count(ast.lists.len(params));
        for p in ast.lists.iter::<DeclId>(params) {
            self.parameter(p)?;
        }
        self.run()?;
        self.special_member(d, def)?;
        self.defer(&[Work::OptStmt(body)]);
        self.run()
    }

    /// What the function's symbol says and no key does. Only a unit with an
    /// `abi_tag`, or one before C++17, has such a name.
    fn linkage_name(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let noexcept_in_type = ast.types.options().noexcept_in_type;
        if noexcept_in_type && !ast.attrs.has_kind(AttrKind::ABI_TAG) {
            self.count(0);
            return Ok(());
        }
        let facts = kiln_abi::mangle::name_facts(ast, d);
        if facts.exception_spec && !noexcept_in_type {
            return Err(fact("exception specification in a linkage name"));
        }
        self.count(facts.abi_tags.len());
        for (at, tag) in &facts.abi_tags {
            self.out.u32(*at);
            self.out.text(tag.as_bytes());
        }
        Ok(())
    }

    /// What code generation reads from another declaration of the function
    /// than its definition `def`: the first one gives the signature and the
    /// label, any of them attributes, contracts and `inline`, and an
    /// instantiation has some from its pattern.
    fn other_declarations(&mut self, first: DeclId, def: DeclId) -> Written {
        let ast = self.ast;
        // The row holds the definition's type too, so this one is a margin.
        // The canonical types of the two are the same, and code generation
        // lowers a signature by canonical types; sema gives a redeclaration
        // the exception specification of an earlier one or rejects it. Only
        // a fact of the type as written (`may_alias`, `aligned`) differs
        // here, and none was found to change the IR.
        self.function_type(ast.decls.get(first).ty())?;
        self.parameter_facts(first);
        let mut chain: Vec<DeclId> = ast.redecls_of(def).collect();
        chain.reverse();
        let spec = |r: DeclId| ast.decls.function(r).map(|f| f.spec).unwrap_or_default();
        if ast.function_contracts(def).is_some() || chain.iter().any(|&r| spec(r).has_contracts()) {
            return Err(fact("function contracts"));
        }
        let pattern = ast.instantiated_from(first);
        let inline = |d: DeclId| ast.redecls_of(d).any(|r| spec(r).is_inline());
        let inlined = ast.redecls_of(first).any(|r| {
            let s = spec(r);
            s.is_inline() || s.implicit_inline() || s.constexpr_kind() != ConstexprKind::None
        });
        self.out.bytes(&[
            u8::from(inline(first)),
            u8::from(inlined),
            u8::from(pattern.is_some_and(inline)),
            spec(first).defaulted() as u8,
        ]);
        // A declaration can add an attribute; one copied from an earlier
        // declaration is there too. Some count only up to the definition.
        let after = chain.iter().position(|&r| r == def).map_or(chain.len(), |i| i + 1);
        let (before, after) = chain.split_at(after);
        self.attrs_of(before, AttrNode::INHERITED)?;
        self.attrs_of(after, AttrNode::INHERITED)?;
        for kind in PATTERN_ATTRS {
            match ast.inherited_attr(def, kind) {
                Some(n) => self.attr_node(n)?,
                None => self.none(),
            }
        }
        // Sema keeps the label at the first declaration, whichever has it.
        match ast.decls.cold.asm_label.get(first) {
            Some(&label) => self.asm_string(label)?,
            None => self.none(),
        }
        Ok(())
    }

    /// How the specialization `d` came to be, and the explicit
    /// instantiation that governs it: its own or that of a class around it.
    fn origin(&mut self, d: DeclId) {
        let ast = self.ast;
        let own = ast
            .spec_info(d)
            .map(|(_, s)| s.kind)
            .or_else(|| ast.member_spec_info(d).map(|(_, m)| m.kind));
        for kind in [own, ast.governing_explicit_inst_kind(d)] {
            self.out.byte(kind.map_or(0, |k| k as u8 + 1));
        }
    }

    /// The function's type, and whether it can throw: the canonical type
    /// of a language year before C++17 does not say.
    pub(super) fn function_type(&mut self, ty: Option<QualType>) -> Written {
        let ast = self.ast;
        self.opt_ty(ty)?;
        let throws = match ty.and_then(|t| ast.types.proto(t)) {
            Some(proto) => throws(ast.types.exc_spec(proto))?,
            None => return Err(UnknownReason::ErrorNode),
        };
        self.out.byte(u8::from(!throws));
        Ok(())
    }

    /// What sema added to a constructor or destructor.
    fn special_member(&mut self, first: DeclId, def: DeclId) -> Written {
        let ast = self.ast;
        match ast.decls.inherited_ctor(def).or_else(|| ast.decls.inherited_ctor(first)) {
            Some(c) => self.decl_ref(c)?,
            None => self.none(),
        }
        let inits: Vec<CtorInit> = ast.ctor_inits(def).copied().collect();
        self.count(inits.len());
        for i in inits {
            self.ctor_init(i)?;
        }
        let cold = &ast.decls.cold;
        match cold.dtor_delete.get(def).or_else(|| cold.dtor_delete.get(first)) {
            Some(&o) => self.decl_ref(o)?,
            None => self.none(),
        }
        let this = cold.dtor_delete_this.get(def).or_else(|| cold.dtor_delete_this.get(first));
        self.defer(&[Work::OptExpr(this.copied())]);
        self.run()
    }

    fn ctor_init(&mut self, i: CtorInit) -> Written {
        // Spelling: the position as written (the list is in the order the
        // subobjects are initialized). Location: the initializer's.
        let CtorInit { target, kind, written_index: _, init, loc: _ } = i;
        self.out.bytes(&[tag::CTOR_INIT, kind as u8]);
        match kind {
            CtorInitKind::Base | CtorInitKind::VirtualBase => {
                self.ty(QualType::unqual(id(target)?))?;
            }
            CtorInitKind::Field | CtorInitKind::IndirectField => {
                self.decl_ref(id(target)?)?;
            }
            CtorInitKind::Delegating => {}
        }
        self.defer(&[Work::Expr(init)]);
        self.run()
    }
}

/// `spec` without the bits that record how the declaration was spelled or
/// when sema computed a fact that the function's type holds.
pub(super) fn meaning(spec: FnSpec) -> FnSpec {
    spec.with_virtual_written(false)
        .with_storage_inherited(false)
        .with_written_attrs(false)
        .with_other_written_attrs(false)
        .with_exc_spec_computed(false)
}

/// Whether a function with this exception specification can throw.
fn throws(spec: ExcSpec) -> Result<bool, UnknownReason> {
    match spec {
        ExcSpec::None | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::False } => Ok(true),
        ExcSpec::Nothrow
        | ExcSpec::DynamicNone
        | ExcSpec::NothrowAttr
        | ExcSpec::BasicNoexcept
        | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::True } => Ok(false),
        ExcSpec::Dynamic(_) => Err(fact("dynamic exception specification")),
        ExcSpec::DependentNoexcept(_)
        | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::Dependent(_) } => {
            Err(UnknownReason::ErrorNode)
        }
        ExcSpec::Deferred(_) => Err(fact("exception specification not computed")),
    }
}

/// The declarations of `d`'s entity, the first one first.
pub(super) fn declarations(ast: &Ast, d: DeclId) -> Vec<DeclId> {
    let mut chain: Vec<DeclId> = ast.redecls_of(d).collect();
    chain.reverse();
    chain
}

fn does_not_throw(ast: &Ast, ty: QualType) -> bool {
    ast.types.proto(ty).is_some_and(|p| throws(ast.types.exc_spec(p)) == Ok(false))
}
