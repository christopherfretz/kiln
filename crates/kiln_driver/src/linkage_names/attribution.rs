//! One index over names the mangler visited. Written references attach
//! spellings to those visits, never decide whether a dependency exists.
use std::sync::Arc;

use kiln_abi::mangle::NameTrace;
use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{QualLink, RefRole};
use kiln_source::{Loc, fx::FxHashSet};

use super::{
    Ast, DeclId, FileId, FrontEnd, FxHashMap, LinkageEntity, LinkageLocation, LinkageUnknown,
    SourceManager, TuLinkage, decl_identity_key,
};

/// A declaration named in one ABI spelling. Multiple substitutions or
/// redeclarations contribute one key and all available spelling sites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkageDependency {
    /// Opaque input identity, always from `decl_identity_key(..., None)`.
    pub key: Arc<[u8]>,
    /// Physical spelling starts in the contributing declaration. An
    /// implicit component can name a declaration without a written use.
    pub occurrences: Arc<[LinkageLocation]>,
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

/// One unclassified row, with the same indices as the known matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undetermined {
    /// Index into [`TuLinkage::entities`].
    pub entity: usize,
    /// Index within the entity, or none if the symbol set itself is unknown.
    pub symbol: Option<usize>,
    /// Why the row cannot be classified.
    pub cause: AttributionUnknown,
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
        /// All rows that could have further matches, shared across queries.
        undetermined: &'a [Undetermined],
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ReverseIndex {
    symbols: FxHashMap<Arc<[u8]>, Vec<Row>>,
    undetermined: Vec<Undetermined>,
}

impl ReverseIndex {
    pub(super) fn new(entities: &[LinkageEntity]) -> Self {
        let mut index = Self::default();
        for (entity, e) in entities.iter().enumerate() {
            match &e.symbols {
                Err(why) => index.undetermined.push(Undetermined {
                    entity,
                    symbol: None,
                    cause: AttributionUnknown::SymbolSet(*why),
                }),
                Ok(rows) => {
                    for (i, row) in rows.iter().enumerate() {
                        match &row.attribution {
                            Err(cause) => index.undetermined.push(Undetermined {
                                entity,
                                symbol: Some(i),
                                cause: *cause,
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
        index
    }
}

impl TuLinkage {
    /// Find all symbol groups whose actual encoding visits at least one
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
        if self.reverse.undetermined.is_empty() {
            DependencyMatches::Complete(dependents)
        } else {
            DependencyMatches::Partial { dependents, undetermined: &self.reverse.undetermined }
        }
    }
}

type Files = FxHashMap<FileId, Arc<str>>;

/// Signature sites are indexed by enclosing declaration and resolved
/// target. A reference to the same target in a different function must
/// not be charged to this one.
pub(super) struct Attributor {
    enabled: bool,
    refs: FxHashMap<(DeclId, DeclId), Vec<Loc>>,
    keys: FxHashMap<DeclId, Option<Arc<[u8]>>>,
}

impl Attributor {
    pub(super) fn new(fe: &FrontEnd<'_, '_>) -> Self {
        let ast = fe.ast;
        let mut refs = FxHashMap::<_, Vec<_>>::default();
        let mut parameters = FxHashSet::default();
        let mut declarators = FxHashSet::default();
        let mut result_sites = Vec::new();
        for (id, r) in ast.written_refs.iter() {
            let Some(target) = r.entity else { continue };
            let Some(mut owner) = ast.written_refs.declared(id).or(r.enclosing) else { continue };
            let parameter = ast.decls.get(owner).kind() == DeclKind::ParmVar;
            if parameter {
                owner = ast
                    .written_refs
                    .prototype_param_owner(owner)
                    .or_else(|| ast.decls.get(owner).ctx())
                    .unwrap_or(owner);
            }
            if let Some(body) = ast.decls.function(owner).and_then(|f| f.body)
                && let Some((bf, start)) =
                    fe.sm.offset_of(fe.sm.expansion_loc(ast.stmts.get(body).loc()))
                && let Some((rf, pos)) = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo))
                && rf == bf
                && pos >= start
            {
                continue;
            }
            let pair = (ast.entity_key(owner), ast.entity_key(target));
            if parameter {
                parameters.insert(pair);
            } else if matches!(r.role, RefRole::Redecl | RefRole::SpecTarget) {
                let mut link = r.qualifier.link();
                while let QualLink::Entry(q) = link {
                    declarators.insert(q);
                    link = ast.written_refs.get(q).qualifier.link();
                }
            } else if matches!(r.role, RefRole::Type | RefRole::Nns | RefRole::Template)
                && matches!(ast.decls.get(owner).kind(), DeclKind::Function | DeclKind::CXXMethod)
                && ast.described_template(owner).is_none()
                && ast.spec_info(owner).is_none()
            {
                result_sites.push((pair, id, r.range.lo));
                continue;
            }
            refs.entry(pair).or_default().push(r.range.lo);
        }
        // In T f(T), the ordinary return spelling is absent even though
        // the same key occurs in the encoded parameter. A tag already
        // carried by the parameter is not derived again from the result.
        // Keep qualified declarator prefixes and template return sites.
        for (pair, id, loc) in result_sites {
            if !parameters.contains(&pair) || declarators.contains(&id) {
                refs.entry(pair).or_default().push(loc);
            }
        }
        Self { enabled: fe.parse_options.written_refs, refs, keys: FxHashMap::default() }
    }

    pub(super) fn resolve(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        owner: DeclId,
        trace: NameTrace,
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
        for raw in trace.declarations {
            let d = ast.first(raw);
            if seen.contains(&d) || ast.is_static_local(d) {
                continue;
            }
            seen.push(d);
            let key = self
                .keys
                .entry(d)
                .or_insert_with(|| decl_identity_key(ast, sm, d, None).map(Arc::from))
                .as_ref()
                .ok_or(AttributionUnknown::Identity)?
                .clone();
            let mut locations = self.sites(ast, sm, owner, d, files);
            if let Some(old) = out.iter_mut().find(|dep| dep.key == key) {
                for site in old.occurrences.iter() {
                    if !locations.contains(site) {
                        locations.push(site.clone());
                    }
                }
                old.occurrences = locations.into();
            } else {
                out.push(LinkageDependency { key, occurrences: locations.into() });
            }
        }
        Ok(out.into_boxed_slice())
    }

    fn sites(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        owner: DeclId,
        d: DeclId,
        files: &mut Files,
    ) -> Vec<LinkageLocation> {
        let mut sites = Vec::new();
        let mut add = |loc| {
            if let Some((file, offset)) = sm.offset_of(sm.spelling_loc(loc)) {
                let file =
                    files.entry(file).or_insert_with(|| Arc::from(sm.file_name(file))).clone();
                let site = LinkageLocation { file, offset };
                if !sites.contains(&site) {
                    sites.push(site);
                }
            }
        };
        let target = ast.entity_key(d);
        for source in
            [Some(owner), ast.instantiated_from(owner), ast.spec_info(owner).map(|(_, s)| s.from)]
                .into_iter()
                .flatten()
        {
            if let Some(occurrences) = self.refs.get(&(ast.entity_key(source), target)) {
                for &loc in occurrences {
                    add(loc);
                }
            }
        }
        if sites.is_empty()
            && let Some((file, offset)) = sm.offset_of(sm.spelling_loc(ast.decls.get(d).loc()))
        {
            let file = files.entry(file).or_insert_with(|| Arc::from(sm.file_name(file))).clone();
            sites.push(LinkageLocation { file, offset });
        }
        sites
    }
}
