//! One index over names the mangler visited. Written references attach
//! spellings to those visits, never decide whether a dependency exists.
use std::sync::Arc;

use kiln_abi::mangle::{NamePosition, NameTrace};
use kiln_ast::decl::DeclKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::ExcSpec;
use kiln_ast::written_refs::{QualLink, RefRole};
use kiln_source::Loc;

use super::{
    Ast, DeclId, FileId, FrontEnd, FxHashMap, LinkageEntity, LinkageLocation, LinkageUnknown,
    SourceManager, TuLinkage, decl_identity_key,
};

/// A declaration contributing to one ABI spelling. Multiple substitutions or
/// redeclarations contribute one key and all available spelling sites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkageDependency {
    /// Opaque input identity, always from `decl_identity_key(..., None)`.
    pub key: Arc<[u8]>,
    /// True when reached only through a return or variable type's
    /// implicit ABI-tag trial. Such a dependency can change a symbol
    /// even if there is no tag in the current translation unit.
    pub tag_conditional: bool,
    /// Physical spelling starts in the contributing declaration. An
    /// implicit component can name a declaration without a written use.
    pub occurrences: Arc<[LinkageLocation]>,
    /// Completeness of these diagnostics, independent of the key and lookup.
    pub sites: DependencySites,
}

/// Whether every contributing mangler visit has a matching spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencySites {
    /// Every visit has physical spelling evidence.
    Exact,
    /// At least one visit lacks an exact match. Any retained sites are genuine.
    Incomplete(SiteCause),
}

/// Why a mangler dependency could not be paired with a written use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteCause {
    /// Expansion locations do not separate the signature from other operands.
    MacroExpansion,
    /// A written conversion-type-id supplies a deduced template argument.
    ConversionTemplate,
    /// A concrete result spelling could not be paired with its specialization.
    SpecializationResult,
    /// No matching written occurrence, for example an implicit prefix.
    NotWritten,
}

/// Why a query cannot rule out additional matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributionUnknown {
    /// The caller did not request attribution.
    NotRequested,
    /// The complete symbol set for the enclosing entity was unavailable.
    SymbolSet(LinkageUnknown),
    /// A declaration visited by the mangler has no usable comparison key.
    Identity,
    /// The walk encountered a name with no resolved declaration.
    Unresolved,
    /// This front end did not retain written occurrences.
    MissingWrittenRefs,
}

/// An upper bound on the declaration keys that can affect a spelling.
/// Uncertified never proves independence, even for an empty key list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DependencyBound {
    /// All possible dependencies in this image, sorted and deduplicated.
    Certified(Arc<[Arc<[u8]>]>),
    /// Some part of the spelling or its identity walk was unavailable.
    #[default]
    Uncertified,
}

impl DependencyBound {
    /// False only for a certified bound disjoint from the supplied keys.
    #[must_use]
    pub fn may_depend_on(&self, keys: &[&[u8]]) -> bool {
        match self {
            Self::Uncertified => true,
            Self::Certified(bound) => {
                keys.iter().any(|key| bound.binary_search_by(|item| item.as_ref().cmp(key)).is_ok())
            }
        }
    }
}

/// One unclassified row, with the same indices as the known matches.
/// Both bounds use the same identity codec as `decl_identity_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undetermined {
    /// Index into [`TuLinkage::entities`].
    pub entity: usize,
    /// Index within the entity, or none if the symbol set itself is unknown.
    pub symbol: Option<usize>,
    /// Why the row cannot be classified.
    pub cause: AttributionUnknown,
    /// Keys in the parsed image, before namespace normalization.
    pub original_keys: DependencyBound,
    /// Keys after the requested rename or selective move. With no projection
    /// these are in the parsed image too (post-edit keys on a post-edit parse).
    pub projected_keys: DependencyBound,
    /// Exact ABI spellings in the parsed image, when available. For an
    /// `Emission::Unknown(Unknown::AnonymousSubobject)` entity or group, this
    /// holds the group's potential ABI spellings (a conservative superset of
    /// what codegen emits; deleted defaulted operations emit no symbol).
    pub original_names: Option<Arc<[Box<str>]>>,
    /// Exact ABI spellings after projection, when independently established.
    /// An identity projection alone does not remangle an edited declaration.
    pub projected_names: Option<Arc<[Box<str>]>>,
}

type Row = (usize, usize);

/// Reverse matches in entity and symbol order. A partial result cannot
/// prove that a plan leaves every other ABI spelling unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencyMatches<'a> {
    /// Every row was classified. Each pair indexes an entity and its symbol.
    Complete(Vec<Row>),
    /// Matches in the classified subset and every row outside that subset.
    Partial {
        /// Matching entity and symbol indices, with duplicates removed.
        dependents: Vec<Row>,
        /// Remaining rows whose original-image bound cannot exclude a match.
        undetermined: Vec<&'a Undetermined>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ReverseIndex {
    symbols: FxHashMap<Arc<[u8]>, Vec<Row>>,
    undetermined: Vec<Undetermined>,
}

impl ReverseIndex {
    pub(super) fn new(
        entities: &[LinkageEntity],
        fe: &FrontEnd<'_, '_>,
        mut evidence: super::bounds::EvidenceMap,
        project: &impl Fn(DeclId) -> Option<Box<[u8]>>,
        normalized: bool,
    ) -> Self {
        let mut index = Self::default();
        for (entity, e) in entities.iter().enumerate() {
            match &e.symbols {
                Err(why) => index.undetermined.push(Undetermined {
                    entity,
                    symbol: None,
                    cause: AttributionUnknown::SymbolSet(*why),
                    original_keys: DependencyBound::Uncertified,
                    projected_keys: DependencyBound::Uncertified,
                    original_names: None,
                    projected_names: None,
                }),
                Ok(rows) => {
                    for (i, row) in rows.iter().enumerate() {
                        match &row.attribution {
                            Err(cause) => index.undetermined.push(Undetermined {
                                entity,
                                symbol: Some(i),
                                cause: *cause,
                                original_keys: DependencyBound::Uncertified,
                                projected_keys: DependencyBound::Uncertified,
                                original_names: Some(Arc::from([row.name.clone()])),
                                projected_names: None,
                            }),
                            Ok(deps) => {
                                for dep in deps {
                                    index
                                        .symbols
                                        .entry(dep.key.clone())
                                        .or_default()
                                        .push((entity, i));
                                }
                            }
                        }
                    }
                }
            }
        }
        for row in &mut index.undetermined {
            let owner = entities[row.entity].decl;
            let visits = evidence.remove(&(owner, row.symbol)).unwrap_or_default();
            row.bound(fe.ast, fe.sm, owner, visits, project, normalized);
        }
        index
    }
}

impl TuLinkage {
    /// All unclassified rows, including those a particular query can exclude.
    #[must_use]
    pub fn undetermined(&self) -> &[Undetermined] {
        &self.reverse.undetermined
    }

    /// Find all symbol groups whose encoding or implicit-tag trial visits at least one
    /// of the supplied original-image keys. Call on the unmodified record
    /// returned by [`super::attributed_linkage_names`]. Inspect every
    /// [`DependencyMatches::Partial`] before making a safety decision.
    #[must_use]
    pub fn symbols_depending_on(&self, keys: &[&[u8]]) -> DependencyMatches<'_> {
        let mut dependents = Vec::new();
        for &key in keys {
            if let Some(rows) = self.reverse.symbols.get(key) {
                dependents.extend_from_slice(rows);
            }
        }
        if keys.len() > 1 {
            dependents.sort_unstable();
            dependents.dedup();
        }
        let undetermined: Vec<_> = self
            .undetermined()
            .iter()
            .filter(|row| row.original_keys.may_depend_on(keys))
            .collect();
        if undetermined.is_empty() {
            DependencyMatches::Complete(dependents)
        } else {
            DependencyMatches::Partial { dependents, undetermined }
        }
    }
}

type Files = FxHashMap<FileId, Arc<str>>;

// Retain the target and position of a reference hidden by a collapsed
// expansion, but never offer its ambiguous location as a spelling.
#[derive(Clone, Copy)]
enum Candidate {
    Written(Loc),
    Collapsed,
}

/// Signature sites are indexed by enclosing declaration and resolved
/// target. A reference to the same target in a different function must
/// not be charged to this one.
pub(super) struct Attributor {
    enabled: bool,
    refs: FxHashMap<(DeclId, DeclId), Vec<(NamePosition, Candidate)>>,
    keys: FxHashMap<DeclId, Option<Arc<[u8]>>>,
}

// Follow the parser's declarator-id and nested-name-specifier links.
// The argument-list spans include every nested reference, even when
// the argument is a template name or contains a second template-id.
fn declarator_positions(ast: &Ast) -> FxHashMap<usize, NamePosition> {
    let refs = &ast.written_refs;
    let mut parts = FxHashMap::default();
    let mut heads = FxHashMap::default();
    for (id, r) in refs.iter() {
        if matches!(r.role, RefRole::Redecl | RefRole::SpecTarget) {
            parts.insert(id.index(), NamePosition::Name);
            heads.insert(r.range.lo, NamePosition::TemplateArgument);
            let mut link = r.qualifier.link();
            while let QualLink::Entry(q) = link {
                let qualifier = refs.get(q);
                parts.insert(q.index(), NamePosition::Name);
                heads.insert(qualifier.range.lo, NamePosition::Name);
                link = qualifier.qualifier.link();
            }
        }
    }
    for &(head, lo, hi) in refs.arg_lists() {
        if let Some(&part) = heads.get(&head) {
            parts.extend((lo..hi).map(|entry| (entry as usize, part)));
        }
    }
    parts
}

impl Attributor {
    pub(super) fn new(fe: &FrontEnd<'_, '_>) -> Self {
        let ast = fe.ast;
        let mut refs = FxHashMap::<_, Vec<_>>::default();
        let declarators = declarator_positions(ast);
        for (id, r) in ast.written_refs.iter() {
            let Some(target) = r.entity else { continue };
            let Some(mut owner) = ast.written_refs.declared(id).or(r.enclosing) else { continue };
            let loc = r.range.lo;
            let mut candidate = Candidate::Written(loc);
            let mut excluded = |start| {
                if fe.sm.is_macro_loc(loc) && fe.sm.expansion_loc(loc) == fe.sm.expansion_loc(start)
                {
                    candidate = Candidate::Collapsed;
                    false
                } else {
                    same_file_at_or_after(fe.sm, loc, start)
                }
            };
            let parameter = ast.decls.get(owner).kind() == DeclKind::ParmVar;
            if parameter {
                if let Some(arg) = ast.decls.param(owner).and_then(|p| p.default_arg)
                    && excluded(ast.begin_loc(arg))
                {
                    continue;
                }
                owner = ast
                    .written_refs
                    .prototype_param_owner(owner)
                    .or_else(|| ast.decls.get(owner).ctx())
                    .unwrap_or(owner);
            }
            // Explicit instantiations inherit the pattern's body, often
            // earlier in this same file. Their written signature supplies
            // template arguments even when those arguments were deduced.
            let directive = ast.explicit_inst_qualifiers(owner).next().is_some();
            if !directive
                && let Some(body) = ast.decls.function(owner).and_then(|f| f.body)
                && excluded(ast.stmts.get(body).loc())
            {
                continue;
            }
            if !parameter
                && ast.decls.get(owner).kind().is_function()
                && (in_exception_operand(ast, fe.sm, owner, loc)
                    || in_explicit_operand(ast, fe.sm, owner, loc))
            {
                continue;
            }
            let position = if let Some(&part) = declarators.get(&id.index()) {
                part
            } else if !parameter && ast.decls.get(owner).kind() == DeclKind::CXXConversion {
                // A conversion-type-id is part of the operator name.
                NamePosition::Name
            } else if directive || (parameter && ast.spec_info(owner).is_some()) {
                // An explicit specialization also spells its template
                // arguments in the substituted parameter types.
                NamePosition::TemplateArgument
            } else if parameter {
                NamePosition::Parameter
            } else if ast.decls.get(owner).kind().is_function()
                && matches!(
                    r.role,
                    RefRole::Type | RefRole::Nns | RefRole::Template | RefRole::Elaborated
                )
            {
                // A substituted result can spell T just as a parameter
                // does, even when T was deduced ([temp.expl.spec]).
                if ast
                    .spec_info(owner)
                    .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
                {
                    NamePosition::TemplateArgument
                } else {
                    NamePosition::Result
                }
            } else if ast.decls.get(owner).kind() == DeclKind::Var {
                if let Some(init) = ast.decls.var(owner).and_then(|v| v.init)
                    && excluded(ast.begin_loc(init))
                {
                    continue;
                }
                NamePosition::VariableTags
            } else {
                NamePosition::Name
            };
            refs.entry((ast.entity_key(owner), ast.entity_key(target)))
                .or_default()
                .push((position, candidate));
        }
        Self { enabled: fe.parse_options.written_refs, refs, keys: FxHashMap::default() }
    }

    pub(super) fn resolve(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        owner: DeclId,
        trace: &NameTrace,
        files: &mut Files,
    ) -> Result<Box<[LinkageDependency]>, AttributionUnknown> {
        if trace.unresolved {
            return Err(AttributionUnknown::Unresolved);
        }
        if !self.enabled {
            return Err(AttributionUnknown::MissingWrittenRefs);
        }
        let mut seen = Vec::new();
        let mut out = Vec::<LinkageDependency>::new();
        for &(raw, position) in &trace.declarations {
            let d = ast.first(raw);
            if seen.contains(&(d, position)) || ast.is_static_local(d) {
                continue;
            }
            seen.push((d, position));
            let key = self
                .keys
                .entry(d)
                .or_insert_with(|| decl_identity_key(ast, sm, d, None).map(Arc::from))
                .as_ref()
                .ok_or(AttributionUnknown::Identity)?
                .clone();
            let conditional = position.tag_conditional();
            let dep = if let Some(old) = out.iter_mut().find(|dep| dep.key == key) {
                // A name already carried in the prefix or signature
                // doesn't derive that tag a second time from the result.
                if conditional && !old.tag_conditional {
                    continue;
                }
                if !conditional && old.tag_conditional {
                    old.occurrences = Arc::default();
                    old.sites = DependencySites::Exact;
                    old.tag_conditional = false;
                }
                old
            } else {
                out.push(LinkageDependency {
                    key,
                    tag_conditional: conditional,
                    occurrences: Arc::default(),
                    sites: DependencySites::Exact,
                });
                out.last_mut().unwrap()
            };
            let mut locations = dep.occurrences.to_vec();
            let mut matched = false;
            let mut collapsed = false;
            self.sites(ast, owner, d, position, |candidate| {
                let Candidate::Written(loc) = candidate else {
                    collapsed = true;
                    return;
                };
                if let Some(site) = location(sm, files, loc) {
                    matched = true;
                    if !locations.contains(&site) {
                        locations.push(site);
                    }
                }
            });
            dep.occurrences = locations.into();
            if !matched && dep.sites == DependencySites::Exact {
                dep.sites =
                    DependencySites::Incomplete(missing_site(ast, owner, position, collapsed));
            }
        }
        // The mangler sees the target namespace, not the host whose
        // placement selects that namespace. This is an implicit edge,
        // never a written occurrence of the host in the signature.
        for host in super::DeclIdentityMove::block_extern_hosts(ast, owner)
            .ok_or(AttributionUnknown::Identity)?
        {
            let key = self
                .keys
                .entry(host)
                .or_insert_with(|| decl_identity_key(ast, sm, host, None).map(Arc::from))
                .as_ref()
                .ok_or(AttributionUnknown::Identity)?
                .clone();
            if let Some(dep) = out.iter_mut().find(|dep| dep.key == key) {
                dep.tag_conditional = false;
                dep.sites = DependencySites::Incomplete(SiteCause::NotWritten);
            } else {
                out.push(LinkageDependency {
                    key,
                    tag_conditional: false,
                    occurrences: Arc::default(),
                    sites: DependencySites::Incomplete(SiteCause::NotWritten),
                });
            }
        }
        Ok(out.into_boxed_slice())
    }

    fn sites(
        &self,
        ast: &Ast,
        owner: DeclId,
        d: DeclId,
        position: NamePosition,
        mut add: impl FnMut(Candidate),
    ) {
        let target = ast.entity_key(d);
        for source in
            [Some(owner), ast.instantiated_from(owner), ast.spec_info(owner).map(|(_, s)| s.from)]
                .into_iter()
                .flatten()
        {
            if let Some(occurrences) = self.refs.get(&(ast.entity_key(source), target)) {
                for &(written, candidate) in occurrences {
                    if written == position
                        || (written == NamePosition::Result && position == NamePosition::ResultTags)
                        // A directive can spell a concrete result where
                        // its primary encodes a bound member (T::type).
                        // Only the tag trial then visits that result.
                        || (written == NamePosition::TemplateArgument
                            && matches!(position, NamePosition::Result | NamePosition::Parameter | NamePosition::ResultTags))
                    {
                        add(candidate);
                    }
                }
            }
        }
    }
}

fn missing_site(ast: &Ast, owner: DeclId, position: NamePosition, collapsed: bool) -> SiteCause {
    if collapsed {
        return SiteCause::MacroExpansion;
    }
    // An implicit instantiation has no written specialization signature.
    // Neither its owner's location nor its pattern supplies that evidence.
    let written = ast.spec_info(owner).is_some_and(|(_, info)| {
        matches!(
            info.kind,
            SpecKind::ExplicitSpecialization
                | SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition
        )
    });
    if written {
        match position {
            NamePosition::TemplateArgument
                if ast.decls.get(owner).kind() == DeclKind::CXXConversion =>
            {
                return SiteCause::ConversionTemplate;
            }
            NamePosition::Result | NamePosition::ResultTags => {
                return SiteCause::SpecializationResult;
            }
            _ => {}
        }
    }
    SiteCause::NotWritten
}

// An explicit-specifier controls conversion eligibility, not the encoded
// conversion-type-id ([dcl.fct.spec], [class.conv.fct]).
fn in_explicit_operand(ast: &Ast, sm: &SourceManager, owner: DeclId, loc: Loc) -> bool {
    ast.decls.cold.explicit_expr.get(owner).is_some_and(|&expr| {
        same_file_at_or_after(sm, loc, ast.begin_loc(expr))
            && same_file_at_or_after(sm, ast.end_loc(expr), loc)
    })
}

// The outer exception specification is not part of a function name.
// Restrict this exclusion to its operand: a trailing result can be
// written after noexcept, and nested function types do encode exceptions.
fn in_exception_operand(ast: &Ast, sm: &SourceManager, owner: DeclId, loc: Loc) -> bool {
    ast.decls
        .written_decl_type(owner)
        .into_iter()
        .chain(ast.decls.get(owner).ty())
        .filter_map(|ty| ast.types.proto_of(ast.types.desugar_top(ty).ty()))
        .any(|proto| {
            let ExcSpec::NoexceptExpr { expr, .. } = ast.types.exc_spec(proto) else {
                return false;
            };
            same_file_at_or_after(sm, loc, ast.begin_loc(expr))
                && same_file_at_or_after(sm, ast.end_loc(expr), loc)
        })
}

fn same_file_at_or_after(sm: &SourceManager, loc: Loc, start: Loc) -> bool {
    let point = |l| sm.offset_of(sm.expansion_loc(l));
    matches!((point(loc), point(start)), (Some((f,x)), Some((g,y))) if f == g && x >= y)
}

fn location(sm: &SourceManager, files: &mut Files, loc: Loc) -> Option<LinkageLocation> {
    let (file, offset) = sm.offset_of(sm.spelling_loc(loc))?;
    let file = files.entry(file).or_insert_with(|| Arc::from(sm.file_name(file))).clone();
    Some(LinkageLocation { file, offset })
}
