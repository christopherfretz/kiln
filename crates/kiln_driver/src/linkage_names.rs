//! TU linkage evidence from the completed front end. See spec/abi.md,
//! “Translation-unit linkage names”. No second parse or code generation.
use std::sync::Arc;

use kiln_abi::emission::{EmissionOpts, Emit};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_abi::vtable::VTableSession;
use kiln_ast::decl::SubstFailedKind;
use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, DefinitionBits};
use kiln_ast::dump::AstNames;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, SourceManager};

use crate::front_end::FrontEnd;
use crate::{DeclIdentityMove, NamespaceRename, decl_identity_key};
pub use kiln_abi::emission::{Always, Elsewhere, Emission, NoSymbol, OnUse, Unknown};
pub use kiln_ast::linkage::{LanguageLinkage, Linkage};

mod anonymous;
mod attribution;
pub use attribution::{
    AttributionUnknown, DependencyBound, DependencyMatches, DependencySites, LinkageDependency,
    SiteCause, Undetermined,
};
use attribution::{Attributor, ReverseIndex};
mod bounds;
mod member_key;
mod modules;
mod nested;
mod objects;
mod providers;
mod rtti;
mod variables;

/// One owned, replayable translation-unit record, in declaration-arena order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuLinkage {
    /// The main file, when the driver entered one.
    pub main_file: Option<Arc<str>>,
    /// One group per first declaration, coalescing failed attempts at the
    /// same specialization, followed by module unit groups.
    pub entities: Vec<LinkageEntity>,
    reverse: ReverseIndex,
}

/// An expansion site in a physical source buffer, not a presumed #line location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkageLocation {
    /// The source manager's file spelling, shared across rows.
    pub file: Arc<str>,
    /// Zero-based byte offset in that file.
    pub offset: u32,
}

/// Which declaration owns the group of ABI names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkageKind {
    /// A named module interface unit or partition (including imports).
    ModuleUnit,
    /// A free or member function.
    Function,
    /// A namespace-scope variable or variable template specialization.
    Variable,
    /// A class-scope static data member, including out-of-line definitions.
    StaticMember,
    /// An enumeration whose type descriptor is required.
    Enum,
    /// A class's virtual tables and RTTI.
    Class,
}

/// Which entry point or object a symbol denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkageVariant {
    /// An Itanium module initialization function.
    ModuleInitializer,
    /// Ordinary function or object.
    Ordinary,
    /// Complete-object constructor.
    C1,
    /// Base-object constructor.
    C2,
    /// Deleting destructor.
    D0,
    /// Complete-object destructor.
    D1,
    /// Base-object destructor.
    D2,
    /// Virtual table group.
    VTable,
    /// Virtual table table.
    Vtt,
    /// This- or return-adjusting entry point of a virtual member.
    Thunk,
    /// Construction virtual table.
    ConstructionVTable,
    /// Type information object.
    TypeInfo,
    /// Type information name.
    TypeInfoName,
    /// Type information for a pointer to this entity.
    PointerTypeInfo,
    /// Type information name for a pointer to this entity.
    PointerTypeInfoName,
    /// A function's externally visible inline static local.
    StaticLocal,
    /// A lifetime-extended temporary with external linkage.
    ReferenceTemporary,
    /// A class-type non-type template parameter object.
    TemplateParameterObject,
    /// Dynamic initialization guard.
    Guard,
    /// Thread-local wrapper.
    TlsWrapper,
    /// Thread-local initialization function.
    TlsInit,
}

/// Why there is no complete set for a declaration. No partial names are returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkageUnknown {
    /// No comparison key for this declaration in the requested identity space.
    Identity,
    /// Invalid, incomplete or unsupported provider information.
    Emission(Unknown),
    /// A dependent ABI component has no supported encoding.
    Mangling,
    /// The initializer or destruction fact was unavailable.
    Initialization,
    /// A descriptor cannot be assigned to this entity in isolation.
    Descriptor,
    /// An unsupported adjustment or construction layout.
    Layout,
}

/// How the source and unit in a linkage record can supply a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// A specific definition, including an explicit instantiation definition.
    Definition,
    /// A source pattern any eligible translation unit may instantiate or emit.
    Pattern,
}

/// One ABI name. Its declaration metadata and comparison key are on the enclosing entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkageSymbol {
    /// Itanium spelling, or the language/assembler label when no mangling applies.
    pub name: Box<str>,
    /// ABI entry point or auxiliary object.
    pub variant: LinkageVariant,
    /// Opaque per-member identity within the enclosing entity, normalized for
    /// the requested move (`None` for the entity's own direct symbols;
    /// `Some(...)` for nested declarations and distinct auxiliary members).
    pub member_key: Option<Box<[u8]>>,
    /// Unprojected input identities and the source spellings which enter this name.
    pub attribution: Result<Box<[LinkageDependency]>, AttributionUnknown>,
    /// Whether a concrete definition is present here. On-use emission
    /// still depends on use and need not produce an object-file entry.
    pub defined_here: bool,
    /// This symbol’s source, including a nested declaration or template body.
    pub provider: Option<LinkageLocation>,
    /// Main file or imported unit supplying the source.
    pub provider_unit: Option<Arc<str>>,
    /// A single definition or a pattern reusable across eligible units.
    pub provider_kind: Option<ProviderKind>,
    /// Where and under what conditions the definition is emitted.
    pub emission: Emission,
}

/// An entity and the complete set of names it contributes to the ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkageEntity {
    /// First declaration in this parse, or the TU for a module unit.
    pub decl: DeclId,
    /// Opaque verification identity, normalized for the requested move.
    pub key: Option<Box<[u8]>>,
    /// The declaration family.
    pub kind: LinkageKind,
    /// Diagnostic spelling, never used as identity.
    pub qualified_name: Box<str>,
    /// First written declaration, when available.
    pub location: Option<LinkageLocation>,
    /// Source of the visible definition, even when imported or suppressed.
    pub definition: Option<LinkageLocation>,
    /// Whether this unit defines the entity, including an imported
    /// discardable variable whose storage this unit can provide.
    pub defined_here: bool,
    /// Definition supplying the primary symbol, if identifiable. In particular,
    /// a visible GNU inline body is not evidence of a provider.
    pub provider: Option<LinkageLocation>,
    /// Main-file spelling, or the owning imported unit key for that provider.
    pub provider_unit: Option<Arc<str>>,
    /// Provider of the primary symbol only. For nested symbols use
    /// [`LinkageSymbol::provider_kind`] and its matching source and unit.
    pub provider_kind: Option<ProviderKind>,
    /// Named-module attachment, if any.
    pub module: Option<Arc<str>>,
    /// External or named-module linkage.
    pub linkage: Linkage,
    /// Language linkage of the declaration.
    pub language: LanguageLinkage,
    /// Inline or implicitly instantiated definition.
    pub inline_odr: bool,
    /// For a class with a key function, whether this TU defines it.
    pub holds_key_function: Option<bool>,
    /// Primary definition status. Nested objects have their own status.
    pub emission: Emission,
    /// Complete symbol set or the reason the entire set is unavailable.
    pub symbols: Result<Box<[LinkageSymbol]>, LinkageUnknown>,
}

/// Collect an owned ABI record in the callback of [`crate::front_end::run_front_end`].
/// Pass the same namespace normalization as [`decl_identity_key`]. It applies
/// only to identity: the symbols always describe the actual parsed image.
/// For split moves use [`linkage_names_after_move`] on the pre image and
/// `linkage_names(&post, None)` on the overlay image. Request
/// [`crate::front_end::FrontEndOptions::static_init_facts`] to resolve
/// guards and dynamic TLS. Compare each symbol’s own emission state.
/// A retained TLS variable can have on-use wrapper and initialization
/// entry points. An unknown set must never compare as an empty set.
#[must_use]
pub fn linkage_names(fe: &FrontEnd<'_, '_>, rename: Option<NamespaceRename<'_>>) -> TuLinkage {
    collect(fe, false, rename.is_some(), |d| decl_identity_key(fe.ast, fe.sm, d, rename))
}

/// Like [`linkage_names`], using the same per-entity move as verification.
/// Construct `movement` from this front end. An unprovable key fails closed.
#[must_use]
pub fn linkage_names_after_move(
    fe: &FrontEnd<'_, '_>,
    movement: &DeclIdentityMove<'_>,
) -> TuLinkage {
    collect(fe, false, true, |d| movement.entity_key(d).ok())
}

/// Build linkage names and their inverted dependency index in one mangler
/// walk. Set [`crate::front_end::FrontEndOptions::written_refs`] before
/// parsing. Dependency keys always describe the original image, regardless
/// of the normalization requested for the enclosing entity.
#[must_use]
pub fn attributed_linkage_names(
    fe: &FrontEnd<'_, '_>,
    rename: Option<NamespaceRename<'_>>,
) -> TuLinkage {
    collect(fe, true, rename.is_some(), |d| decl_identity_key(fe.ast, fe.sm, d, rename))
}

/// Like [`linkage_names_after_move`], also collecting symbol dependencies.
/// The move projects only the verification key, never a plan's input keys.
#[must_use]
pub fn attributed_linkage_names_after_move(
    fe: &FrontEnd<'_, '_>,
    movement: &DeclIdentityMove<'_>,
) -> TuLinkage {
    collect(fe, true, true, |d| movement.entity_key(d).ok())
}

struct PendingSymbol {
    symbol: LinkageSymbol,
    trace: Option<mangle::NameTrace>,
}

type Symbols = Result<Vec<PendingSymbol>, LinkageUnknown>;

fn symbol(
    variant: LinkageVariant,
    name: String,
    emission: Emission,
    anon: &mut AnonIds,
) -> PendingSymbol {
    symbol_with_key(variant, None, name, emission, anon)
}

fn symbol_with_key(
    variant: LinkageVariant,
    member_key: Option<Box<[u8]>>,
    name: String,
    emission: Emission,
    anon: &mut AnonIds,
) -> PendingSymbol {
    PendingSymbol {
        symbol: LinkageSymbol {
            name: name.into(),
            variant,
            member_key,
            emission,
            attribution: Err(AttributionUnknown::NotRequested),
            defined_here: false,
            provider: None,
            provider_unit: None,
            provider_kind: None,
        },
        trace: anon.take_name_trace(),
    }
}

struct Record<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    emit: Emit<'a>,
    anon: AnonIds,
    tags: member_key::TagNumbers,
    key_of: &'a dyn Fn(DeclId) -> Option<Box<[u8]>>,
    subobjects: anonymous::Checks,
    tables: VTableSession<'a>,
    rtti: bool,
    descriptors: rtti::Demands,
    main: Option<FileId>,
    files: FxHashMap<FileId, Arc<str>>,
    locals: FxHashMap<DeclId, Vec<DeclId>>,
    attribution: Option<Attributor>,
    nested: FxHashMap<DeclId, Vec<(DeclId, LinkageKind)>>,
    temporaries: FxHashMap<DeclId, Vec<u32>>,
    has_parameter_objects: bool,
    evidence: bounds::EvidenceMap,
    /// First declarations of what a use or the end of the translation
    /// unit instantiated and handed to code generation.
    instantiated_vars: FxHashSet<DeclId>,
    handed_over_vars: FxHashSet<DeclId>,
}

#[allow(clippy::too_many_lines)]
fn collect(
    fe: &FrontEnd<'_, '_>,
    trace: bool,
    normalized: bool,
    key: impl Fn(DeclId) -> Option<Box<[u8]>>,
) -> TuLinkage {
    let ast = fe.ast;
    let opts = fe.parse_options;
    let mut record = Record {
        ast,
        sm: fe.sm,
        emit: Emit::new(
            ast,
            EmissionOpts {
                c: ast.lang_c,
                gnu89_inline: opts.gnu89_inline,
                clang_compat: opts.clang_compat,
            },
        ),
        tables: VTableSession::new(ast, fe.target),
        anon: AnonIds::new().with_clang_compat(opts.clang_compat),
        tags: member_key::TagNumbers::default(),
        key_of: &key,
        subobjects: anonymous::Checks::default(),
        rtti: opts.rtti,
        descriptors: rtti::Demands::default(),
        main: fe.main_file,
        files: FxHashMap::default(),
        locals: FxHashMap::default(),
        attribution: trace.then(|| Attributor::new(fe)),
        nested: FxHashMap::default(),
        temporaries: FxHashMap::default(),
        has_parameter_objects: false,
        evidence: bounds::EvidenceMap::default(),
        instantiated_vars: ast
            .templates
            .end_of_tu_defs()
            .iter()
            .chain(ast.templates.ref_var_insts().iter().map(|(_, _, v)| v))
            .map(|&v| ast.first(v))
            .collect(),
        handed_over_vars: ast.handed_over_vars(),
    };
    if trace {
        record.anon.enable_name_trace();
    }
    let mut decls = Vec::new();
    let mut classes = Vec::new();
    for d in ast.decls.ids() {
        let decl = ast.decls.get(d);
        let k = decl.kind();
        let kind = match k {
            DeclKind::TemplateParamObject => {
                record.has_parameter_objects = true;
                continue;
            }
            DeclKind::LifetimeExtendedTemporary => {
                if let Some(t) = ast.decls.lifetime_extended(d) {
                    record
                        .temporaries
                        .entry(ast.first(t.extending))
                        .or_default()
                        .push(t.mangling_index);
                }
                continue;
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                if ast.is_function_local(d) && ast.is_static_local(d) {
                    if let Some(f) = mangle::enclosing_function(ast, d) {
                        record.locals.entry(ast.first(f)).or_default().push(d);
                    }
                    continue;
                }
                if variables::is_member(ast, d) {
                    LinkageKind::StaticMember
                } else {
                    LinkageKind::Variable
                }
            }
            DeclKind::Enum => LinkageKind::Enum,
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => LinkageKind::Class,
            k if k.is_function() && k != DeclKind::CXXDeductionGuide => LinkageKind::Function,
            _ => continue,
        };
        if ast.first(d) != d || !record.group_candidate(d) {
            continue;
        }
        match record.symbol_group(d, kind) {
            Some(nested::Group::Standalone(linkage)) => decls.push((d, kind, linkage, true)),
            Some(nested::Group::Unattributed(linkage)) => decls.push((d, kind, linkage, false)),
            Some(nested::Group::Nested(owner)) => {
                record.nested.entry(owner).or_default().push((d, kind));
            }
            None => continue,
        }
        if kind == LinkageKind::Class {
            classes.push(d);
        }
    }
    record.descriptors = rtti::demands(ast, opts.rtti, classes.into_iter());
    decls.retain(|&(d, k, _, _)| {
        k != LinkageKind::Enum
            || record.descriptors.descriptors.contains_key(&d)
            || record.descriptors.unsupported.contains(&d)
    });
    let main_file = fe.main_file.map(|f| record.path(f));
    let mut entities: Vec<_> = decls
        .into_iter()
        .map(|(d, k, l, attributable)| {
            record.entity(d, k, l, if attributable { key(d) } else { None })
        })
        .collect();
    coalesce_failed_attempts(&mut entities);
    record.module_units(&mut entities);
    let reverse = ReverseIndex::new(&entities, fe, record.evidence, &key, normalized);
    TuLinkage { main_file, entities, reverse }
}

// A trapped substitution can leave a distinct first declaration in the
// arena. A later deduction, for example after completing a class, can
// form the very same specialization. Prefer that entire group (including
// unknown evidence) and retain its position before indexing symbols.
// Only proven-empty failures may be discarded. Never merge two providers
// or treat unkeyed attempts as identical.
fn coalesce_failed_attempts(entities: &mut Vec<LinkageEntity>) {
    let failed = |e: &LinkageEntity| {
        e.emission == Emission::NoSymbol(NoSymbol::FailedSubstitution)
            && e.symbols.as_ref().is_ok_and(|s| s.is_empty())
    };
    let mut attempts = FxHashMap::default();
    let mut discard = FxHashSet::default();
    // Retain the first attempt if the specialization never formed.
    for e in entities.iter().rev() {
        if failed(e)
            && let Some(key) = e.key.as_deref()
            && let Some(later) = attempts.insert(key, e.decl)
        {
            discard.insert(later);
        }
    }
    if attempts.is_empty() {
        return;
    }
    for e in entities.iter() {
        if e.kind == LinkageKind::Function
            && !failed(e)
            && let Some(key) = e.key.as_deref()
            && let Some(attempt) = attempts.remove(key)
        {
            discard.insert(attempt);
        }
    }
    if !discard.is_empty() {
        entities.retain(|e| !discard.contains(&e.decl));
    }
}

impl Record<'_> {
    fn path(&mut self, file: FileId) -> Arc<str> {
        self.files.entry(file).or_insert_with(|| Arc::from(self.sm.file_name(file))).clone()
    }

    fn location(&mut self, d: DeclId) -> Option<LinkageLocation> {
        let (file, offset) =
            self.sm.offset_of(self.sm.expansion_loc(self.ast.decls.get(d).loc()))?;
        Some(LinkageLocation { file: self.path(file), offset })
    }

    fn failed_signature(&self, r: DeclId) -> bool {
        self.ast.decls.get(r).has(DeclFlags::INVALID)
            && matches!(
                self.ast.decls.subst_failed(r),
                Some(SubstFailedKind::FunctionSignature | SubstFailedKind::ExplicitSpecifier)
            )
    }

    // The general emission query describes a potential provider even
    // for a declaration formed during overload resolution. Here the AST
    // is finished, including end-of-unit instantiations. Refine only
    // direct implicit specializations that never acquired a definition,
    // an odr-use, a retention obligation or a vtable slot.
    fn function_emission(&mut self, d: DeclId, def: Option<DeclId>) -> Emission {
        let ast = self.ast;
        if self.subobjects.uncertain(ast, d) {
            return Emission::Unknown(Unknown::AnonymousSubobject);
        }
        let usual = self.emit.function(d);
        // [class.local]/2: a member function of a local class cannot be
        // defined outside its class definition. A bodiless local-class member
        // therefore has no definition anywhere: if never odr-used, not
        // virtual (referenced by the vtable), and not retained, it produces
        // no symbol; otherwise the program lacks a definition (ill-formed).
        if usual == Emission::Elsewhere(Elsewhere::NoDefinition)
            && member_key::is_local_class_member(ast, d)
        {
            let obligated = ast.redecls_of(d).any(|r| {
                ast.decls.get(r).has(DeclFlags::USED)
                    || ast.decls.function(r).is_none_or(|f| f.spec.is_virtual())
            }) || self.emit.retained(d);
            return if obligated {
                Emission::Unknown(Unknown::Invalid)
            } else {
                Emission::NoSymbol(NoSymbol::DeclarationOnly)
            };
        }
        if def.is_some()
            || !matches!(
                usual,
                Emission::OnUse(OnUse::ImplicitInstantiation)
                    | Emission::Elsewhere(Elsewhere::NoDefinition)
                    | Emission::Unknown(Unknown::Invalid)
            )
            || !ast.spec_info(d).is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation)
            || ast.module_attachment(d).is_some()
            || ast.redecls_of(d).any(|r| {
                ast.decls.get(r).has(DeclFlags::USED)
                    || ast.decls.function(r).is_none_or(|f| f.spec.is_virtual())
                    || self.emit.owned_by_imported_unit(r)
            })
            || self.emit.retained(d)
        {
            return usual;
        }
        if usual == Emission::Unknown(Unknown::Invalid) {
            // INVALID on its own can come from a diagnosed error. Demand
            // affirmative trapped-substitution evidence for every redecl.
            return if ast.redecls_of(d).all(|r| self.failed_signature(r)) {
                Emission::NoSymbol(NoSymbol::FailedSubstitution)
            } else {
                usual
            };
        }
        Emission::NoSymbol(NoSymbol::DeclarationOnly)
    }

    fn definition(&self, d: DeclId, kind: LinkageKind) -> Option<DeclId> {
        let ast = self.ast;
        match kind {
            LinkageKind::Function => ast.redecls_of(d).find(|&r| {
                ast.decls.function(r).is_some_and(|f| {
                    // A failed candidate can inherit =delete or =default
                    // from its pattern before signature substitution fails.
                    f.body.is_some()
                        || ((f.spec.defaulted() != Defaulted::No || f.spec.is_deleted())
                            && !self.failed_signature(r))
                })
            }),
            LinkageKind::Class | LinkageKind::Enum => ast.definition(d),
            // `Cg::emit_global_var` skips a specialization that is only
            // declared here (WP-5674).
            _ if ast.is_declared_only_var_spec(d, &self.handed_over_vars) => None,
            _ => ast.redecls_of(d).find(|&r| ast.is_var_definition(r)),
        }
    }

    fn emission(&mut self, d: DeclId, kind: LinkageKind, def: Option<DeclId>) -> Emission {
        match kind {
            LinkageKind::Enum => Emission::OnUse(OnUse::Inline),
            LinkageKind::Class => match self.emit.class(d) {
                Emission::NoSymbol(NoSymbol::NotDynamic)
                    if self.descriptors.classes.contains(&d) =>
                {
                    Emission::OnUse(OnUse::Inline)
                }
                other => other,
            },
            LinkageKind::Function => self.function_emission(d, def),
            _ => self.variable_emission(d, def),
        }
    }

    fn entity(
        &mut self,
        d: DeclId,
        kind: LinkageKind,
        linkage: Linkage,
        key: Option<Box<[u8]>>,
    ) -> LinkageEntity {
        let ast = self.ast;
        let def = self.definition(d, kind);
        let emission = self.emission(d, kind, def);
        let mut qualified_name = String::new();
        AstNames::new(ast).write_qualified_spec_name(d, &mut qualified_name);
        let key_function = (kind == LinkageKind::Class
            && !matches!(emission, Emission::NoSymbol(_)))
        .then(|| self.emit.key_function(d))
        .flatten();
        let holds_key_function = key_function
            .map(|(_, body)| body.is_some_and(|f| !self.emit.owned_by_imported_unit(f)));
        let provider =
            self.provider(d, kind, def, emission, key_function.and_then(|(_, body)| body));
        let inline_odr = match kind {
            LinkageKind::Function => self.emit.fn_is_inline(d),
            LinkageKind::Class | LinkageKind::Enum => matches!(emission, Emission::OnUse(_)),
            _ => {
                ast.is_inline_variable(d)
                    || self.emit.var_instantiation_linkage(d)
                        == Some(kiln_abi::emission::VariableInstantiation::Implicit)
            }
        } || matches!(emission, Emission::OnUse(OnUse::ImplicitInstantiation));
        let reflections = self.anon.reflection_literals();
        // A proven empty set needs no spelling. A separate descriptor
        // obligation can still invalidate that proof.
        let mut anon_subobject = false;
        let mut missing_member_key = false;
        let mut symbols = match self.group_names(d, kind, def, emission, &provider) {
            Ok(group) => {
                anon_subobject = group.anon_subobject;
                missing_member_key = group.missing_member_key;
                Ok(group.rows)
            }
            Err(why) => Err(why),
        };
        let bad_expr = !self.anon.take_unmangleable().is_empty();
        let order_dependent = self.anon.take_order_dependent_ids();
        if !self.anon.take_unlaid_member_pointers().is_empty()
            || bad_expr
            || order_dependent
            || self.anon.reflection_literals() != reflections
        {
            symbols = Err(LinkageUnknown::Mangling);
        } else if anon_subobject && let Ok(rows) = &symbols {
            // Every row in the group mangled cleanly. Record potential ABI
            // spellings; Evidence::group withholds certified bounds whenever
            // any row lacks a complete, resolved NameTrace (WP-5382).
            if !rows.is_empty() {
                self.evidence.insert((d, None), bounds::Evidence::group(rows));
            }
            symbols = Err(LinkageUnknown::Emission(Unknown::AnonymousSubobject));
        } else if (key.is_none() || missing_member_key)
            && let Ok(rows) = &symbols
            && !rows.is_empty()
        {
            // A complete group can have an unknown comparison or member key.
            // Retain its actual names as evidence, never as an identified match.
            self.evidence.insert((d, None), bounds::Evidence::group(rows));
            symbols = Err(LinkageUnknown::Identity);
        }
        LinkageEntity {
            decl: d,
            key,
            kind,
            linkage,
            qualified_name: qualified_name.into(),
            location: self.location(d),
            definition: def.and_then(|r| self.definition_location(r)),
            defined_here: provider.defined_here,
            provider: provider.site,
            provider_unit: provider.unit,
            provider_kind: provider.kind,
            module: modules::attachment(ast, d),
            language: ast.language_linkage(d),
            inline_odr,
            holds_key_function,
            emission,
            symbols: symbols.map(|rows| self.finish_names(d, rows)),
        }
    }

    fn finish_names(&mut self, d: DeclId, rows: Vec<PendingSymbol>) -> Box<[LinkageSymbol]> {
        rows.into_iter()
            .enumerate()
            .map(|(i, mut row)| {
                if let (Some(index), Some(trace)) = (&mut self.attribution, row.trace) {
                    row.symbol.attribution =
                        index.resolve(self.ast, self.sm, d, &trace, &mut self.files);
                    if row.symbol.attribution.is_err() {
                        self.evidence.insert((d, Some(i)), bounds::Evidence::symbol(&trace));
                    }
                }
                row.symbol
            })
            .collect()
    }

    fn function_names(&mut self, d: DeclId, emission: Emission) -> Symbols {
        use LinkageVariant as V;
        let ast = self.ast;
        let decl = ast.decls.get(d);
        let mut out = Vec::new();
        let variants: &[(V, Structor)] = match decl.kind() {
            DeclKind::CXXConstructor => {
                let abstract_ = decl
                    .ctx()
                    .and_then(|c| ast.definition(c))
                    .and_then(|c| ast.decls.record(c))
                    .is_some_and(|r| r.defn.contains(DefinitionBits::ABSTRACT));
                if abstract_ {
                    &[(V::C2, Structor::Base)]
                } else {
                    &[(V::C1, Structor::Complete), (V::C2, Structor::Base)]
                }
            }
            DeclKind::CXXDestructor => {
                if ast
                    .redecls_of(d)
                    .any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_virtual()))
                {
                    &[
                        (V::D0, Structor::Deleting),
                        (V::D1, Structor::Complete),
                        (V::D2, Structor::Base),
                    ]
                } else {
                    &[(V::D1, Structor::Complete), (V::D2, Structor::Base)]
                }
            }
            _ => &[],
        };
        if variants.is_empty() {
            out.push(symbol(
                V::Ordinary,
                mangle::mangle_decl(ast, &mut self.anon, d),
                emission,
                &mut self.anon,
            ));
        } else {
            for &(kind, variant) in variants {
                out.push(symbol(
                    kind,
                    mangle::mangle_structor(ast, &mut self.anon, d, variant),
                    emission,
                    &mut self.anon,
                ));
            }
        }
        self.thunks(d, emission, &mut out)?;
        self.local_names(d, emission, &mut out)?;
        Ok(out)
    }

    fn thunks(
        &mut self,
        d: DeclId,
        emission: Emission,
        out: &mut Vec<PendingSymbol>,
    ) -> Result<(), LinkageUnknown> {
        let ast = self.ast;
        if !ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_virtual())) {
            return Ok(());
        }
        let decl = ast.decls.get(d);
        let class = decl.ctx().ok_or(LinkageUnknown::Layout)?;
        let layout = self.tables.vtable_layout(class).map_err(|_| LinkageUnknown::Layout)?;
        let variants: &[Structor] = if decl.kind() == DeclKind::CXXDestructor {
            &[Structor::Complete, Structor::Deleting]
        } else {
            &[Structor::Complete]
        };
        let mut seen = FxHashSet::default();
        for &(method, th) in &layout.method_thunks {
            if ast.first(method) != d || !seen.insert((th.this, th.ret)) {
                continue;
            }
            for &v in variants {
                let name = mangle::mangle_thunk(ast, &mut self.anon, d, v, th.this, th.ret);
                out.push(symbol_with_key(
                    LinkageVariant::Thunk,
                    Some(member_key::thunk_key(v, th.this, th.ret)),
                    name,
                    emission,
                    &mut self.anon,
                ));
            }
        }
        Ok(())
    }

    fn class_names(
        &mut self,
        owner: DeclId,
        d: DeclId,
        emission: Emission,
        missing_member_key: &mut bool,
    ) -> Symbols {
        use LinkageVariant as V;
        let ast = self.ast;
        let mut out = Vec::new();
        let mut push = |kind, prefix| {
            let emission = if !self.rtti && matches!(kind, V::TypeInfo | V::TypeInfoName) {
                Emission::OnUse(OnUse::Inline)
            } else {
                emission
            };
            out.push(symbol(
                kind,
                mangle::mangle_class_special(ast, &mut self.anon, prefix, d),
                emission,
                &mut self.anon,
            ));
        };
        let dynamic = ast
            .definition(d)
            .and_then(|id| ast.decls.record(id))
            .is_some_and(|r| r.defn.is_dynamic());
        if dynamic {
            push(V::VTable, "_ZTV");
        }
        if self.descriptors.classes.contains(&d) {
            push(V::TypeInfo, "_ZTI");
            push(V::TypeInfoName, "_ZTS");
        }
        if ast
            .definition(d)
            .and_then(|r| ast.decls.record(r))
            .is_some_and(|r| r.defn.contains(DefinitionBits::HAS_VIRTUAL_BASES))
        {
            push(V::Vtt, "_ZTT");
            let layout = self.tables.vtt(d).map_err(|_| LinkageUnknown::Layout)?;
            let subs = self.tables.subobjects(d);
            for sub in layout.vtables.iter().skip(1) {
                let &(so, off) = subs.list.get(usize::from(sub.0)).ok_or(LinkageUnknown::Layout)?;
                let off = i64::try_from(off).map_err(|_| LinkageUnknown::Layout)?;
                let name = mangle::mangle_ctor_vtable(ast, &mut self.anon, d, off, so.class);
                let mkey = member_key::ctor_vtable_key(
                    ast,
                    &mut self.tags,
                    owner,
                    off,
                    so.class,
                    self.key_of,
                );
                if mkey.is_none() {
                    *missing_member_key = true;
                }
                out.push(symbol_with_key(
                    V::ConstructionVTable,
                    mkey,
                    name,
                    emission,
                    &mut self.anon,
                ));
            }
        }

        if let Some(types) = self.descriptors.descriptors.get(&d) {
            for &q in types {
                let is_enum = ast.types.as_enum(q).is_some();
                let pair = if is_enum {
                    [V::TypeInfo, V::TypeInfoName]
                } else {
                    [V::PointerTypeInfo, V::PointerTypeInfoName]
                };
                let mkey = if is_enum {
                    None
                } else {
                    let k =
                        member_key::pointer_rtti_key(ast, &mut self.tags, owner, q, self.key_of);
                    if k.is_none() {
                        *missing_member_key = true;
                    }
                    k
                };
                for (kind, prefix) in pair.into_iter().zip(["_ZTI", "_ZTS"]) {
                    let name = mangle::mangle_rtti(ast, &mut self.anon, q, prefix);
                    out.push(symbol_with_key(
                        kind,
                        mkey.clone(),
                        name,
                        Emission::OnUse(OnUse::Inline),
                        &mut self.anon,
                    ));
                }
            }
        }
        Ok(out)
    }
}
