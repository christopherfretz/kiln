//! The rows of a unit: which entities have one, and what a function row
//! holds beside the walk over the body.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use kiln_abi::emission::{EmissionOpts, EmissionQuery};
use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::decl::{
    CtorInit, CtorInitKind, DeclFlags, DeclKind as K, FieldData, FnSpec, FunctionData,
};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::StringLitId;
use kiln_ast::types::ExcSpec;
use kiln_ast::types::NoexceptValue;
use kiln_ast::visibility::{VisibilityOptions, VisibilityQuery};
use kiln_ast::{Ast, AttrId, DeclId, QualType};
use kiln_source::SourceManager;

use super::class::named_class;
use super::cover::{Cover, Written as Recorded};
use super::live::{Live, init_order};
use super::local::{embedded, holder, in_function};
use super::masks::Sites;
use super::names::{Names, sorted};
use super::stream::{SideIndex, Stream, Walker, Work, Written, fact, id, tag};
use super::{
    Digest, NoRowStream, OutcomeConfig, OutcomeMap, Row, RowKind, RowState, SCHEME, UnitOutcome,
    UnknownReason,
};
use crate::UnkeyableReason;
use crate::target::target_of;

/// The outcome of one unit, and what its live rows recorded.
pub(super) fn unit(
    ast: &Ast,
    sm: &SourceManager,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
) -> (UnitOutcome, Cover) {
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
    };
    let mut cover = Cover::default();
    if out.unknown.is_some() {
        return (out, cover);
    }
    let target = target_of(ast);
    let mut names = Names::new(ast, &target, map, Sites::new(ast, sm, cfg));
    out.unit = unit_items(ast, &mut names, cfg, map);
    // What the keys of the items name is no row's, but their symbol names
    // follow from the entities it depends on.
    let (_, depends) = split_named(ast, names.take_named());
    let visibility = VisibilityQuery::new(ast, VisibilityOptions::default());
    // A row is written when a root or a live row first leads to it: what
    // the unit's code cannot depend on is only listed.
    let mut live = Live::new(ast);
    live.reach(&depends);
    while let Some((d, kind)) = live.next() {
        let mut w = Walker::new(ast, &mut names, d);
        let written = write(&mut w, kind, d, &visibility);
        let mut refs = std::mem::take(&mut w.refs);
        let defined = sorted(std::mem::take(&mut w.defined));
        let state = match written {
            Ok(()) => RowState::Digest(w.digest()),
            Err(r) => RowState::Unknown(r),
        };
        add(&mut out, &mut names, Row { kind, decl: d, live: true, state });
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
            live.reach(holder(ast, e).as_slice());
        }
        cover.add(Recorded { decl: d, refs, defined, named: owed });
    }
    let forced = std::mem::take(&mut live.forced);
    for (d, kind) in live.rest() {
        let state = RowState::NotLive;
        add(&mut out, &mut names, Row { kind, decl: d, live: false, state });
    }
    cover.reconcile(ast, &forced, &mut out);
    out.init_order = init_order(ast, &mut names);
    if let Some(r) = names.rejected {
        out.unknown = Some(UnknownReason::MapRejected(r));
        out.unit = RowState::Unknown(UnknownReason::MapRejected(r));
        out.rows.clear();
        out.unkeyed.clear();
        cover = Cover::default();
    }
    (out, cover)
}

/// The local types that keys name, and the entities with a row of their own
/// that they depend on (`Ordinals::depend`). A pattern has no row.
fn split_named(ast: &Ast, named: Box<[DeclId]>) -> (Vec<DeclId>, Vec<DeclId>) {
    let (local, mut depends): (Vec<_>, Vec<_>) = named.into_iter().partition(|&d| embedded(ast, d));
    depends.retain(|&d| !is_pattern(ast, d));
    (local, depends)
}

fn add(out: &mut UnitOutcome, names: &mut Names<'_>, mut row: Row) {
    let key = match row_key(names, row.kind, row.decl) {
        Ok(k) => k,
        Err(r) => {
            row.state = RowState::Unknown(UnknownReason::Unkeyable(r));
            out.unkeyed.push(row);
            return;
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
fn write(w: &mut Walker<'_, '_>, kind: RowKind, d: DeclId, vis: &VisibilityQuery<'_>) -> Written {
    let written = match kind {
        RowKind::Function => w.function(d, vis),
        RowKind::Variable => w.variable_row(d, vis),
        RowKind::MemberInit => w.member_init_row(d),
        RowKind::Class => w.class_row(d, vis),
        RowKind::Enumeration => w.enumeration_row(d, vis),
        RowKind::Declared => w.declared_row(d, vis),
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
    let target = target_of(ast);
    let mut names = Names::new(ast, &target, map, Sites::new(ast, sm, cfg));
    let firsts = || ast.decls.ids().filter(|&d| d == ast.first(d) && !is_predeclared_tag(ast, d));
    let mut found: Vec<(RowKind, DeclId)> = firsts()
        .filter_map(|d| Some((row_kind(ast, d)?, d)))
        .filter(|&(kind, d)| row_key(&mut names, kind, d) == Ok(key))
        .collect();
    if let Some(r) = names.rejected {
        return Err(NoRowStream::Unknown(UnknownReason::MapRejected(r)));
    }
    if found.is_empty() {
        // An entity that has no row of its own and that a live row names.
        found = firsts()
            .filter(|&d| row_kind(ast, d).is_none())
            .map(|d| (RowKind::Declared, d))
            .filter(|&(kind, d)| row_key(&mut names, kind, d) == Ok(key))
            .collect();
    }
    let mut found = found.into_iter();
    let Some((kind, d)) = found.next() else { return Err(NoRowStream::NoRow) };
    if found.next().is_some() {
        return Err(NoRowStream::Unknown(UnknownReason::DuplicateKey));
    }
    let visibility = VisibilityQuery::new(ast, VisibilityOptions::default());
    let mut w = Walker::new(ast, &mut names, d).indexed();
    write(&mut w, kind, d, &visibility).map_err(NoRowStream::Unknown)?;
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
    // With `node_places` the unit has no rows.
    let OutcomeConfig { literal_table, node_places: _, ordered_pragmas } = cfg;
    let mut s = Stream::new();
    s.bytes(&[u8::from(literal_table), u8::from(ordered_pragmas)]);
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
    ast: &Ast,
    names: &mut Names<'_>,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
) -> RowState {
    let moves = match map {
        OutcomeMap::Identity => false,
        OutcomeMap::Namespace(_) | OutcomeMap::Move(_) => true,
    };
    let mut s = Stream::new();
    for d in ast.decls.ids() {
        if let Err(r) = unit_item(ast, names, d, moves, &mut s) {
            return RowState::Unknown(r);
        }
    }
    for &lib in &ast.dependent_libraries {
        s.byte(tag::UNIT_LIBRARY);
        literal(&mut s, ast, lib);
    }
    let OutcomeConfig { literal_table: _, node_places: _, ordered_pragmas } = cfg;
    if !ordered_pragmas && ast.attrs.has_silent_pragma() {
        return RowState::Unknown(fact("pragma that changed no declaration"));
    }
    RowState::Digest(core_only(&s))
}

/// What the declaration `d` adds to [`unit_items`], under a map that `moves`
/// something or not.
fn unit_item(ast: &Ast, names: &mut Names<'_>, d: DeclId, moves: bool, s: &mut Stream) -> Written {
    let kind = ast.decls.get(d).kind();
    if kind == K::FileScopeAsm {
        let text = ast
            .file_scope_asm_string(d)
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::StringLiteral)
            .ok_or(UnknownReason::ErrorNode)?;
        s.byte(tag::UNIT_ASM);
        literal(s, ast, ast.exprs.string_lit(text));
        return Ok(());
    }
    let entity = |names: &mut Names<'_>| {
        names.decl_key(d).map_err(|r| UnknownReason::RefersToUnkeyable(d, r))
    };
    // An `alias` or `ifunc` makes a symbol without a definition. The row of
    // its entity holds the target by reference. A `weakref` makes none.
    if d == ast.first(d)
        && row_kind(ast, d).is_none()
        && let Some((is_ifunc, target)) = ast.alias_definition(d)
        && !is_pattern(ast, d)
    {
        // The mangled name of a moved entity is another one after the edit:
        // equal strings are then no equal targets.
        if moves && ast.strings.bytes(target).starts_with(b"_Z") {
            return Err(UnknownReason::SymbolNameString);
        }
        s.byte(tag::UNIT_ALIAS);
        s.u128(entity(names)?);
        s.byte(u8::from(is_ifunc));
        literal(s, ast, target);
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
            s.byte(tag::UNIT_PRAGMA);
            s.u128(entity(names)?);
            s.u32(u32::from(kind.0));
            if label {
                literal(s, ast, id(a)?);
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
/// context.
pub(super) fn is_pattern(ast: &Ast, at: DeclId) -> bool {
    let mut scope = Some(at);
    while let Some(d) = scope {
        let n = ast.decls.get(d);
        if n.kind().is_function() && n.flags().contains(DeclFlags::DEPENDENT_CTX) {
            return true;
        }
        scope = n.ctx();
    }
    kiln_abi::odr::is_templated(ast, at)
}

/// The kind of the row entity `d` (a first declaration) has: `None` for a
/// declaration without a definition, a pattern, and what is written inside
/// another row. All declarations of `d` decide it: the first can be one in
/// a block.
pub(super) fn row_kind(ast: &Ast, d: DeclId) -> Option<RowKind> {
    if embedded(ast, d) {
        return None;
    }
    let (kind, at) = match ast.decls.get(d).kind() {
        K::Function | K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
            // `alias` and `ifunc` define a function without a body.
            let at = if ast.alias_definition(d).is_some() {
                ast.definition(d).unwrap_or(d)
            } else {
                let def = ast.definition(d)?;
                ast.decls.function(def)?.body?;
                def
            };
            (RowKind::Function, at)
        }
        K::CXXRecord | K::ClassTemplateSpecialization => {
            let def = ast.definition(d)?;
            // Its fields are in the row of the class it is in.
            if ast.is_anonymous_record(d) && named_class(ast, d) != d {
                return None;
            }
            (RowKind::Class, def)
        }
        K::Enum => (RowKind::Enumeration, ast.definition(d)?),
        K::Field => {
            let FieldData { bit_width: _, init, flags: _ } = *ast.decls.field(d)?;
            init?;
            (RowKind::MemberInit, d)
        }
        K::Var | K::VarTemplateSpecialization => {
            let defines = |&r: &DeclId| {
                ast.is_var_definition(r) || ast.decls.var(r).is_some_and(|v| v.init.is_some())
            };
            // `alias` defines a variable that is only declared.
            let alias = || {
                ast.alias_definition(d)?;
                ast.redecls_of(d).find(|&r| !in_function(ast, r))
            };
            let def =
                ast.definition(d).or_else(|| ast.redecls_of(d).find(defines)).or_else(alias)?;
            if in_function(ast, def) {
                return None;
            }
            (RowKind::Variable, def)
        }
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

impl Walker<'_, '_> {
    /// The row of the function whose first declaration is `d`.
    fn function(&mut self, d: DeclId, visibility: &VisibilityQuery<'_>) -> Written {
        let ast = self.ast;
        let def = ast.definition(d).unwrap_or(d);
        let Some(f) = ast.decls.function(def) else { return Err(UnknownReason::ErrorNode) };
        // Identity: the redeclaration link and the template link's target.
        // How the specialization came to be is written by `origin`.
        let FunctionData { redecl: _, params, body, spec, templ: _ } = *f;
        let node = ast.decls.get(def);
        self.reach_owner(d);
        self.out.bytes(&[tag::FUNCTION, node.kind() as u8]);
        self.function_type(node.ty())?;
        self.out.u32(meaning(spec).bits());
        self.out.byte(visibility.visibility(def) as u8);
        if spec.has_contracts() {
            return Err(fact("function contracts"));
        }
        // Strong, weak or on use: how a template's instantiation came to be
        // and what every declaration says of `inline` decide it.
        let emission = ast.fn_emission(d, EmissionOpts::default());
        self.out.text(format!("{emission:?}").as_bytes());
        self.origin(d);
        // Every declaration can add an attribute or an `asm` label; one
        // copied from an earlier declaration is there too.
        let chain = self.declarations(def);
        self.labels_and_attributes(&chain)?;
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
        let Some(proto) = ty.and_then(|t| ast.types.proto(t)) else {
            return Err(UnknownReason::ErrorNode);
        };
        let throws = match ast.types.exc_spec(proto) {
            ExcSpec::None | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::False } => 0,
            ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::True } => 1,
            ExcSpec::Dynamic(_) => return Err(fact("dynamic exception specification")),
            ExcSpec::DependentNoexcept(_)
            | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::Dependent(_) } => {
                return Err(UnknownReason::ErrorNode);
            }
            ExcSpec::Deferred(_) => return Err(fact("exception specification not computed")),
        };
        self.out.byte(throws);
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
