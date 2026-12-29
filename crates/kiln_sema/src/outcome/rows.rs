//! The rows of a unit: which entities have one, and what a function row
//! holds beside the walk over the body.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{
    ConstexprKind, CtorInit, CtorInitKind, DeclFlags, DeclKind as K, EnumData, FieldData, FnSpec,
    FunctionData,
};
use kiln_ast::multiversion::MvKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::ExcSpec;
use kiln_ast::types::NoexceptValue;
use kiln_ast::visibility::{Visibility, VisibilityOptions, VisibilityQuery};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_source::SourceManager;

use super::class::named_class;
use super::live::{Live, init_order};
use super::local::in_function;
use super::masks::Sites;
use super::names::Names;
use super::order::{Emitted, Place, order};
use super::stream::{Stream, Walker, Work, Written, fact, id, not_covered, tag};
use super::{
    Digest, OutcomeConfig, OutcomeMap, Row, RowKind, RowState, SCHEME, Uncovered, UnitOutcome,
    UnknownReason,
};
use crate::UnkeyableReason;
use crate::target::target_of;

/// The outcome of one unit.
pub(super) fn unit(
    ast: &Ast,
    sm: &SourceManager,
    cfg: OutcomeConfig,
    map: OutcomeMap<'_>,
) -> UnitOutcome {
    let mut out = UnitOutcome {
        scheme: SCHEME,
        config: config(ast, cfg),
        unknown: unit_unknown(ast, cfg, map),
        unit: unit_items(ast),
        rows: BTreeMap::new(),
        unkeyed: Vec::new(),
        init_order: RowState::Digest(core_only(Stream::new())),
    };
    if out.unknown.is_some() {
        return out;
    }
    let target = target_of(ast);
    let mut names = Names::new(ast, &target, map, Sites::new(ast, sm, cfg));
    let options = Options::new(ast);
    let mut emitted = Vec::new();
    // A row is written when a root or a live row first leads to it: what
    // the unit's code cannot depend on is only listed.
    let mut live = Live::new(ast);
    while let Some((d, kind)) = live.next() {
        names.begin_row(d);
        let mut w = Walker::new(ast, &mut names, d);
        let written = write(&mut w, kind, d, &options).and_then(|()| w.check_definitions());
        live.reach(&w.refs);
        let state = match written {
            Ok(()) => RowState::Digest(w.digest()),
            Err(r) => RowState::Unknown(r),
        };
        let refs = (kind == RowKind::Function && written.is_ok()).then_some(w.refs);
        let key = add(&mut out, &mut names, Row { kind, decl: d, live: true, state });
        if let (Some(key), Some(refs)) = (key, refs) {
            let place = Place::of(ast, d, &options.emission);
            let def = options.emission[0].fn_body(d).unwrap_or(d);
            let nothrow = ast.decls.get(d).ty().is_some_and(|t| does_not_throw(ast, t));
            emitted.push(Emitted { first: d, def, key, refs, place, nothrow });
        }
    }
    if let RowState::Digest(_) = out.unit {
        let mut s = Stream::new();
        out.unit = match order(ast, &emitted, &mut s) {
            Ok(()) => RowState::Digest(core_only(s)),
            Err(r) => RowState::Unknown(r),
        };
    }
    for (d, kind) in live.rest() {
        let state = RowState::NotLive;
        add(&mut out, &mut names, Row { kind, decl: d, live: false, state });
    }
    out.init_order = init_order(ast, &mut names);
    super::local::check_defaults(ast, &names, &mut out);
    if let Some(r) = names.rejected {
        out.unknown = Some(UnknownReason::MapRejected(r));
        out.rows.clear();
        out.unkeyed.clear();
    }
    out
}

/// The queries whose answer depends on the command line, once for each
/// setting that an [`Ast`] does not hold: two units that differ under one
/// of them are different, whichever the caller used for both.
#[derive(Debug)]
struct Options<'a> {
    visibility: Vec<VisibilityQuery<'a>>,
    emission: [Emit<'a>; 2],
}

impl<'a> Options<'a> {
    fn new(ast: &'a Ast) -> Self {
        use Visibility::{Default as Shown, Hidden, Protected};
        let mut visibility = Vec::new();
        for clang_compat in [22, 21] {
            for (value, ty, inlines_hidden) in [
                (Shown, Shown, false),
                (Shown, Shown, true),
                (Hidden, Hidden, false),
                (Hidden, Shown, false),
                (Protected, Protected, false),
            ] {
                let o = VisibilityOptions { value, ty, inlines_hidden, clang_compat };
                visibility.push(VisibilityQuery::new(ast, o));
            }
        }
        let emission = [22, 21].map(|clang_compat| {
            Emit::new(ast, EmissionOpts { clang_compat, c: false, gnu89_inline: false })
        });
        Self { visibility, emission }
    }
}

/// Writes the row of `d`.
fn write(w: &mut Walker<'_, '_>, kind: RowKind, d: DeclId, options: &Options<'_>) -> Written {
    let vis = &options.visibility[0];
    match kind {
        RowKind::Function => w.function(d, options),
        RowKind::Variable => w.variable_row(d, vis),
        RowKind::MemberInit => w.member_init_row(d),
        RowKind::Class => w.class_row(d, vis),
        RowKind::Enumeration => w.enumeration_row(d, vis),
        RowKind::Declared => w.declared_row(d, vis),
    }
}

/// Adds the row; its key, when it has one.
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
pub(super) const fn core_only(s: Stream) -> Digest {
    Digest { core: s.finish(), position: 0, name_text: 0, spelled_text: 0 }
}

/// The settings the [`Ast`] holds. The rest of the command line and the
/// target are the caller's.
fn config(ast: &Ast, cfg: OutcomeConfig) -> u128 {
    // With `node_places` the unit has no rows.
    let OutcomeConfig { literal_table, node_places: _ } = cfg;
    let mut s = Stream::new();
    s.bytes(&[u8::from(literal_table), u8::from(ast.freestanding), ast.contract_semantic as u8]);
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

/// The items of the unit that have no entity.
fn unit_items(ast: &Ast) -> RowState {
    if ast.decls.ids().any(|d| ast.decls.get(d).kind() == K::FileScopeAsm) {
        return RowState::Unknown(not_covered(Uncovered::Decl(K::FileScopeAsm)));
    }
    if !ast.dependent_libraries.is_empty() {
        return RowState::Unknown(fact("#pragma comment(lib)"));
    }
    RowState::Digest(core_only(Stream::new()))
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
fn is_pattern(ast: &Ast, at: DeclId) -> bool {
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

/// The declaration that makes code generation emit function `d`: the one
/// with the body it emits (`emit_global_fn`), or `d` itself when it emits
/// something without one, the resolver of a `cpu_dispatch` function and an
/// `alias` or `ifunc`.
fn emitted_function(ast: &Ast, d: DeclId) -> Option<DeclId> {
    Emit::new(ast, EmissionOpts::default()).fn_body(d).or_else(|| {
        let bodiless = ast.mv_kind(d) == MvKind::CpuDispatch || is_alias(ast, d);
        bodiless.then_some(d)
    })
}

/// Whether a declaration of function or variable `d` has the attribute.
pub(super) fn has_attr(ast: &Ast, d: DeclId, kind: AttrKind) -> bool {
    ast.attrs.has_kind(kind) && Emit::new(ast, EmissionOpts::default()).has_fn_attr(d, kind)
}

fn is_alias(ast: &Ast, d: DeclId) -> bool {
    [AttrKind::ALIAS, AttrKind::IFUNC].into_iter().any(|k| has_attr(ast, d, k))
}

/// The declaration that makes code generation emit variable `d`: a
/// definition, with or without an initializer (`emit_global_var`), an
/// instantiation of a variable template (`instantiated_var_def`,
/// `emit_explicit_inst_var`), or the initializer in the class of a constant
/// member that is defined elsewhere, which a use can fold.
fn emitted_variable(ast: &Ast, d: DeclId) -> Option<DeclId> {
    ast.redecls_of(d).find(|&r| {
        let instantiated = ast.spec_info(r).is_some_and(|(_, s)| {
            s.kind == SpecKind::ImplicitInstantiation
                || s.kind == SpecKind::ExplicitInstantiationDefinition
        });
        let initialized = ast.decls.var(r).is_some_and(|v| v.init.is_some());
        !in_function(ast, r)
            && !is_pattern(ast, r)
            && (ast.is_var_definition(r) || instantiated || initialized || is_alias(ast, r))
    })
}

/// The kind of the row entity `d` (a first declaration) has: `None` for a
/// declaration that defines nothing, a pattern, and what is written inside
/// another row. All declarations of `d` decide it: the first can be one in
/// a block. Whether something is defined is what code generation asks.
pub(super) fn row_kind(ast: &Ast, d: DeclId) -> Option<RowKind> {
    if super::local::embedded(ast, d) {
        return None;
    }
    let (kind, at) = match ast.decls.get(d).kind() {
        K::Function | K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
            (RowKind::Function, emitted_function(ast, d)?)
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
        K::Var | K::VarTemplateSpecialization => (RowKind::Variable, emitted_variable(ast, d)?),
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
    fn function(&mut self, d: DeclId, options: &Options<'_>) -> Written {
        let ast = self.ast;
        let def = if ast.alias_definition(d).is_some() {
            ast.definition(d).unwrap_or(d)
        } else {
            options.emission[0].fn_body(d).ok_or_else(|| fact("function emitted without a body"))?
        };
        let Some(f) = ast.decls.function(def) else { return Err(UnknownReason::ErrorNode) };
        // Identity: the redeclaration link and the template link's target.
        // How the specialization came to be is written by `origin`.
        let FunctionData { redecl: _, params, body, spec, templ: _ } = *f;
        let node = ast.decls.get(def);
        self.reach_owner(d);
        self.out.bytes(&[tag::FUNCTION, node.kind() as u8]);
        self.function_type(node.ty())?;
        self.out.u32(meaning(spec).bits());
        for query in &options.visibility {
            let lv = query.lv(def);
            self.out.bytes(&[lv.vis as u8, u8::from(lv.explicit)]);
        }
        // Strong, weak or on use: how a template's instantiation came to be
        // and what every declaration says of `inline` decide it.
        for rules in &options.emission {
            self.out.text(format!("{:?}", rules.function(d)).as_bytes());
        }
        self.origin(d);
        self.linkage_name(d)?;
        self.other_declarations(d, def)?;
        self.library_identity(&self.declarations(def))?;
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
            Some(&label) => self.string(label),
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
/// when sema computed a fact that the function's type holds, and without
/// `inline`, which any declaration can say (`other_declarations`).
pub(super) fn meaning(spec: FnSpec) -> FnSpec {
    spec.with_inline(false)
        .with_implicit_inline(false)
        .with_virtual_written(false)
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

fn does_not_throw(ast: &Ast, ty: QualType) -> bool {
    ast.types.proto(ty).is_some_and(|p| throws(ast.types.exc_spec(p)) == Ok(false))
}
