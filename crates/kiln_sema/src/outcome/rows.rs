//! The rows of a unit: which entities have one, and what a function row
//! holds beside the walk over the body.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use kiln_abi::emission::{EmissionOpts, EmissionQuery};
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{
    CtorInit, CtorInitKind, DeclFlags, DeclKind as K, FieldData, FnSpec, FunctionData,
};
use kiln_ast::multiversion::MvKind;
use kiln_ast::types::ExcSpec;
use kiln_ast::types::NoexceptValue;
use kiln_ast::visibility::{VisibilityOptions, VisibilityQuery};
use kiln_ast::{Ast, AttrId, DeclId, QualType};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;

use super::local::in_function;
use super::masks::Sites;
use super::names::Names;
use super::stream::{Stream, Walker, Work, Written, fact, id, not_covered, tag};
use super::{
    Digest, OutcomeConfig, OutcomeMap, Row, RowKind, RowState, SCHEME, Uncovered, UnitOutcome,
    UnknownReason,
};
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
        unknown: unit_unknown(ast, map),
        unit: unit_items(ast),
        rows: BTreeMap::new(),
        unkeyed: Vec::new(),
    };
    if out.unknown.is_some() {
        return out;
    }
    let target = target_of(ast);
    let mut names = Names::new(ast, &target, map, Sites::new(ast, sm, cfg));
    let visibility = VisibilityQuery::new(ast, VisibilityOptions::default());
    let mut functions = FxHashSet::default();
    let mut refs = Vec::new();
    for d in ast.decls.ids() {
        if d != ast.first(d) || is_predeclared_tag(ast, d) {
            continue;
        }
        let Some(kind) = row_kind(ast, d) else { continue };
        let state = if kind == RowKind::Function {
            functions.insert(d);
            let mut w = Walker::new(ast, &mut names, d);
            match w.function(d, &visibility) {
                Ok(()) => {
                    refs.append(&mut w.refs);
                    RowState::Digest(w.digest())
                }
                Err(r) => RowState::Unknown(r),
            }
        } else {
            RowState::Unknown(not_covered(Uncovered::Row(kind)))
        };
        add(&mut out, &mut names, Row { kind, decl: d, live: true, state });
    }
    // What a written stream names and no definition here describes.
    refs.sort_unstable_by_key(|d| d.index());
    refs.dedup();
    for d in refs {
        if !functions.contains(&d) && row_kind(ast, d).is_none() {
            let kind = RowKind::Declared;
            let state = RowState::Unknown(not_covered(Uncovered::Row(kind)));
            add(&mut out, &mut names, Row { kind, decl: d, live: true, state });
        }
    }
    if let Some(r) = names.rejected {
        out.unknown = Some(UnknownReason::MapRejected(r));
        out.rows.clear();
        out.unkeyed.clear();
    }
    out
}

fn add(out: &mut UnitOutcome, names: &mut Names<'_>, mut row: Row) {
    let key = match names.decl_key(row.decl) {
        Ok(k) => {
            let mut s = Stream::new();
            s.byte(row.kind as u8);
            s.u128(k);
            s.finish()
        }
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
            e.get_mut().state = RowState::Unknown(UnknownReason::DuplicateKey);
        }
    }
}

/// A digest without masked sites.
const fn core_only(s: Stream) -> Digest {
    Digest { core: s.finish(), position: 0, name_text: 0, spelled_text: 0 }
}

/// The settings the [`Ast`] holds. The rest of the command line and the
/// target are the caller's.
fn config(ast: &Ast, cfg: OutcomeConfig) -> u128 {
    let OutcomeConfig { literal_table } = cfg;
    let mut s = Stream::new();
    s.bytes(&[u8::from(literal_table), u8::from(ast.freestanding), ast.contract_semantic as u8]);
    s.finish()
}

fn unit_unknown(ast: &Ast, map: OutcomeMap<'_>) -> Option<UnknownReason> {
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
fn is_predeclared_tag(ast: &Ast, d: DeclId) -> bool {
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

/// The declaration that defines function `d` without a body: with `alias`,
/// `ifunc` or `cpu_dispatch`.
fn defined_without_body(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.alias_definition(d).is_none() && ast.mv_kind(d) != MvKind::CpuDispatch {
        return None;
    }
    let defines = |&r: &DeclId| {
        ast.lists.iter::<AttrId>(ast.attrs.of_decl(r)).any(|a| {
            let kind = ast.attrs.get(a).kind;
            kind == AttrKind::ALIAS || kind == AttrKind::IFUNC || kind == AttrKind::CPU_DISPATCH
        })
    };
    ast.redecls_of(d).find(defines)
}

/// The kind of the row entity `d` (a first declaration) has: `None` for a
/// declaration without a definition, a pattern, and what is written inside
/// another row. All declarations of `d` decide it: the first can be one in
/// a block.
fn row_kind(ast: &Ast, d: DeclId) -> Option<RowKind> {
    let (kind, at) = match ast.decls.get(d).kind() {
        K::Function | K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
            if let Some(at) = defined_without_body(ast, d) {
                (RowKind::Function, at)
            } else {
                let def = ast.definition(d)?;
                ast.decls.function(def)?.body?;
                (RowKind::Function, def)
            }
        }
        K::CXXRecord | K::ClassTemplateSpecialization => (RowKind::Class, ast.definition(d)?),
        K::Enum => (RowKind::Enumeration, ast.definition(d)?),
        K::Field => {
            let FieldData { bit_width: _, init, flags: _ } = *ast.decls.field(d)?;
            init?;
            (RowKind::MemberInit, d)
        }
        K::Var | K::VarTemplateSpecialization => {
            let initialized = |&r: &DeclId| ast.decls.var(r).is_some_and(|v| v.init.is_some());
            let def = ast.definition(d).or_else(|| ast.redecls_of(d).find(initialized))?;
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
        let mut chain: Vec<DeclId> = ast.redecls_of(def).collect();
        chain.reverse();
        self.attrs_of(&chain, AttrNode::INHERITED)?;
        match chain.iter().find_map(|&r| ast.decls.cold.asm_label.get(r)) {
            Some(&label) => self.string(label),
            None => self.none(),
        }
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
    fn function_type(&mut self, ty: Option<QualType>) -> Written {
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
fn meaning(spec: FnSpec) -> FnSpec {
    spec.with_virtual_written(false)
        .with_storage_inherited(false)
        .with_written_attrs(false)
        .with_other_written_attrs(false)
        .with_exc_spec_computed(false)
}
