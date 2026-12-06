//! Exact lexical openings named by a written namespace using-directive.

use std::ops::Range;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::decl_extents::{DeclExtent, NamespaceDef};
use kiln_ast::exact_map::{FileIdentity, file_identity_in_sm, is_before_in_tu};
use kiln_ast::ids::{DeclId, StmtId};
use kiln_ast::names::DeclName;
use kiln_ast::stmt::StmtKind;
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, RefRole, WrittenRef, WrittenRefId,
};
use kiln_lex::{Lexer, Punct, TokKind};
use kiln_pp::{ImageUnit, IncContext, IncKind, PpRecord, RecordFlags};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager, Span};

/// One lexical opening, including its declaration id and raw source extents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamespaceOpening {
    /// The opening and its position within a nested namespace definition.
    pub definition: NamespaceDef,
    /// The opening's declaration extent in the same source manager.
    pub extent: DeclExtent,
}

impl NamespaceOpening {
    /// The loaded file's identity and the component name's byte range.
    /// Unlike the opening's declaration id and locations, this key can
    /// be compared across parses of the same source. A nested definition
    /// has a distinct name range for each opening.
    pub fn source_key(&self, sm: &SourceManager) -> Option<(FileIdentity, Range<u32>)> {
        source_key(sm, self.definition.name?)
    }
}

/// One name in the directive and the lexical openings of the namespace it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenNamespaceOpenings {
    /// The name's written reference in the same AST.
    pub reference: WrittenRefId,
    /// The declaration named by the written token, possibly a namespace alias.
    pub written: DeclId,
    /// The canonical namespace declaration, after resolving aliases.
    pub namespace: DeclId,
    /// Openings proved reachable at the directive, in declaration table order.
    pub openings: Vec<NamespaceOpening>,
    /// All reachable declarations of the named alias at this component's
    /// lookup site, in declaration table order. One surviving declaration
    /// with a valid target path is enough.
    /// Each id has a record in [`UsingDirectiveOpenings::aliases`].
    pub alias_declarations: Vec<DeclId>,
}

/// Names and lexical opening evidence for a namespace using-directive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsingDirectiveOpenings {
    /// The written using-directive declaration.
    pub directive: DeclId,
    /// The written leading `::`, when present.
    pub global_colon: Option<Loc>,
    /// Components of the written qualifier, from left to right.
    pub qualifier: Vec<WrittenNamespaceOpenings>,
    /// The terminal written name and nominated namespace.
    pub nominated: WrittenNamespaceOpenings,
    /// Evidence for the alias declarations listed by the written path
    /// and by other aliases' targets. Each declaration occurs once.
    pub aliases: Vec<NamespaceAliasDependency>,
}

/// An alias declaration and the namespace evidence at its own target site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamespaceAliasDependency {
    /// One declaration of an alias named by a written path component.
    pub declaration: DeclId,
    /// The alias declaration's physical extent.
    pub extent: DeclExtent,
    /// The loaded file identity and alias name byte range.
    pub source_key: (FileIdentity, Range<u32>),
    /// The innermost lexical namespace opening containing the alias,
    /// when it is inside one.
    pub containing_opening: Option<NamespaceOpening>,
    /// The leading `::` of the target, when present.
    pub global_colon: Option<Loc>,
    /// Qualifier components of the alias's target, in source order.
    pub qualifier: Vec<WrittenNamespaceOpenings>,
    /// The final written name and the openings reachable at the alias.
    pub target: WrittenNamespaceOpenings,
}

/// Why the exact-site query could not provide a complete answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsingDirectiveOpeningError {
    /// A required source evidence table was unavailable or truncated.
    MissingSourceEvidence,
    /// The reference id does not identify the terminal name of a directive.
    NotUsingDirective,
    /// The parser did not establish a unique directive or component binding.
    UnresolvedNamespace(WrittenRefId),
    /// A nested-name-specifier component has no written namespace name.
    UnsupportedQualifier(WrittenRefId),
    /// The directive's spelling could not be mapped to its written name path.
    UnsupportedDirectiveSpelling,
    /// The directive or a component uses a macro expansion.
    MacroSpelling,
    /// A component reaches outside the scope written or directly
    /// enclosing the directive, for example through a using-directive
    /// or an omitted inline namespace.
    UnwrittenLookupPath(WrittenRefId),
    /// The directive's source position or translation unit could not be proved.
    UnprovenSite(DeclId),
    /// A visible opening has no complete, directly spelled extent.
    MissingOpeningExtent(DeclId),
    /// A visible opening has a macro-spelled header token.
    MacroOpening(DeclId),
    /// Source or import provenance could not establish the opening's visibility.
    UnprovenVisibility(DeclId),
    /// No reachable lexical opening was found for a bound namespace.
    NoReachableOpening(DeclId),
    /// The alias's written declaration, target, or containing opening
    /// could not be proved at its own declaration site.
    UnprovenAlias(DeclId),
}

/// Index of lexical namespace openings in one parsed translation unit.
///
/// Build this once for a batch of queries. It requires written references,
/// declaration extents and the preprocessing record from the same parse.
#[derive(Debug)]
pub struct UsingDirectiveOpeningIndex<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    namespaces: FxHashMap<DeclId, Vec<DeclId>>,
    alias_declarations: FxHashMap<(AliasScope, DeclName), Vec<DeclId>>,
    alias_blocks: FxHashMap<DeclId, StmtId>,
    alias_targets: FxHashMap<DeclId, Option<WrittenRefId>>,
    images: FxHashMap<&'a str, Vec<&'a ImageUnit>>,
}

use UsingDirectiveOpeningError as Error;

impl<'a> UsingDirectiveOpeningIndex<'a> {
    /// Indexes the translation unit's namespace declarations and image origins.
    pub fn new(ast: &'a Ast, sm: &'a SourceManager, pp: &'a PpRecord) -> Self {
        let mut namespaces: FxHashMap<_, Vec<_>> = FxHashMap::default();
        let mut aliases = Vec::new();
        let mut has_block_alias = false;
        for id in ast.decls.ids() {
            let decl = ast.decls.get(id);
            if decl.kind() == DeclKind::Namespace && !decl.flags().contains(DeclFlags::IMPLICIT) {
                namespaces.entry(ast.first(id)).or_default().push(id);
            }
            if decl.kind() == DeclKind::NamespaceAlias {
                aliases.push(id);
                has_block_alias |= !ast.is_file_context(id);
            }
        }
        // Lookup replaces the preceding alias and does not link redeclarations.
        let alias_blocks = if has_block_alias { block_aliases(ast) } else { FxHashMap::default() };
        let mut alias_declarations: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for id in aliases {
            if let Some(key) = alias_key(ast, &alias_blocks, id) {
                alias_declarations.entry(key).or_default().push(id);
            }
        }
        let mut images: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for image in pp.images() {
            images.entry(image.module.as_ref()).or_default().push(image);
        }
        let mut alias_targets = FxHashMap::default();
        for (id, row) in ast.written_refs.iter() {
            if row.role == RefRole::NamespaceAlias
                && let Some(alias) = row.enclosing
            {
                alias_targets.entry(alias).and_modify(|target| *target = None).or_insert(Some(id));
            }
        }
        Self { ast, sm, pp, namespaces, alias_declarations, alias_blocks, alias_targets, images }
    }

    /// Looks up the opening evidence for a directive's terminal written name.
    ///
    /// Only openers whose visibility can be ordered against this exact site
    /// are returned. A known later opening is excluded. If the position of an
    /// opening is unproved, the query returns a named error for the entire site.
    pub fn query(&self, id: WrittenRefId) -> Result<UsingDirectiveOpenings, Error> {
        let refs = &self.ast.written_refs;
        let gaps = self.pp.gaps();
        if !refs.is_on()
            || !self.ast.decl_extents.is_on()
            || gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
            || gaps.contains(RecordFlags::TRUNCATED)
        {
            return Err(Error::MissingSourceEvidence);
        }
        let row = self.reference(id).filter(|r| r.role == RefRole::UsingDirective);
        let row = row.ok_or(Error::NotUsingDirective)?;
        let directive = row
            .enclosing
            .filter(|&d| self.ast.decls.get(d).kind() == DeclKind::UsingDirective)
            .ok_or(Error::UnresolvedNamespace(id))?;
        let site = self.directive_site(directive, row.range)?;
        let mut resolved = FxHashMap::default();
        let path = self.lookup_path(directive, id, row, site, &mut resolved)?;
        let target = self.ast.using_target(directive).map(|ns| self.ast.first(ns));
        if target != Some(path.terminal.namespace) {
            return Err(Error::UnresolvedNamespace(id));
        }
        self.check_spelling(site.loc, &path, None)?;
        let aliases = self.alias_dependencies(&path, &mut resolved)?;
        Ok(UsingDirectiveOpenings {
            directive,
            global_colon: path.global_colon,
            qualifier: path.qualifier,
            nominated: path.terminal,
            aliases,
        })
    }

    fn lookup_path(
        &self,
        owner: DeclId,
        id: WrittenRefId,
        row: &WrittenRef,
        site: SourceStream,
        resolved: &mut FxHashMap<DeclId, DeclId>,
    ) -> Result<NamespacePath, Error> {
        let refs = &self.ast.written_refs;
        let terminal = self.named_openings(id, row, site, resolved)?;
        let mut qualifier = Vec::new();
        let mut current = id;
        let mut link = row.qualifier.link();
        let global_colon = loop {
            match link {
                QualLink::None => break None,
                QualLink::Global => {
                    let colon =
                        refs.global_colon(current).ok_or(Error::UnsupportedQualifier(current))?;
                    if !colon.is_file() {
                        return Err(Error::MacroSpelling);
                    }
                    break Some(colon);
                }
                QualLink::Specifier => return Err(Error::UnsupportedQualifier(current)),
                QualLink::Entry(part) => {
                    // Links go back to the previously recorded component.
                    let row = self.reference(part).filter(|r| {
                        part < current && r.role == RefRole::Nns && r.enclosing == Some(owner)
                    });
                    let row = row.ok_or(Error::UnsupportedQualifier(part))?;
                    qualifier.push(self.named_openings(part, row, site, resolved)?);
                    current = part;
                    link = row.qualifier.link();
                }
            }
        };
        qualifier.reverse();
        let path = NamespacePath { global_colon, qualifier, terminal };
        self.check_lookup_path(owner, &path)?;
        Ok(path)
    }

    fn reference(&self, id: WrittenRefId) -> Option<&WrittenRef> {
        (id.index() < self.ast.written_refs.len()).then(|| self.ast.written_refs.get(id))
    }

    fn directive_site(&self, directive: DeclId, name: Span) -> Result<SourceStream, Error> {
        let extent = self.ast.decl_extent(directive).ok_or(Error::UnprovenSite(directive))?;
        if extent.name != name {
            return Err(Error::UnprovenSite(directive));
        }
        let site = self.ast.decls.get(directive).loc();
        let through_name = Span::new(site, name.hi);
        if site.is_macro() || name.lo.is_macro() || name.hi.is_macro() {
            return Err(Error::MacroSpelling);
        }
        if !self.file_span(through_name) {
            return Err(Error::UnprovenSite(directive));
        }
        if self.ast.modules.owner(directive).unit != 0 {
            return Err(Error::UnprovenSite(directive));
        }
        self.source_stream(site).ok_or(Error::UnprovenSite(directive))
    }

    fn check_lookup_path(&self, owner: DeclId, path: &NamespacePath) -> Result<(), Error> {
        let ast = self.ast;
        let scope_key = |ctx| ast.primary_context(ast.redecl_context(ctx));
        let mut scope = path.global_colon.map(|_| ast.tu);
        for part in path.components() {
            // An alias is found where it is declared. The next component
            // is looked up in the namespace the alias denotes.
            let parent = ast.decls.get(part.written).ctx().map(scope_key);
            let direct = if let Some(scope) = scope {
                parent == Some(scope)
            } else {
                std::iter::successors(ast.decls.get(owner).ctx(), |&ctx| ast.decls.get(ctx).ctx())
                    .any(|ctx| Some(scope_key(ctx)) == parent)
            };
            if !direct {
                return Err(Error::UnwrittenLookupPath(part.reference));
            }
            scope = Some(part.namespace);
        }
        Ok(())
    }

    fn check_spelling(
        &self,
        site: Loc,
        path: &NamespacePath,
        alias: Option<(DeclId, Span)>,
    ) -> Result<(), Error> {
        let refs = &self.ast.written_refs;
        let end = refs.get(path.terminal.reference).range.hi;
        let bad = alias
            .map_or(Error::UnsupportedDirectiveSpelling, |(decl, _)| Error::UnprovenAlias(decl));
        let (file, begin, end) = self.sm.editable_file_range(Span::new(site, end)).ok_or(bad)?;
        let (base, _) = self.sm.entry_bounds(site).ok_or(bad)?;
        let opts = self.ast.placement_lex_options.ok_or(bad)?;
        let symbols = self.ast.symbols();
        let mut lex = Lexer::new_in_range(self.sm, symbols, file, begin..end, base, opts);
        lex.set_keep_comments(false);
        let keywords: &[&str] =
            if alias.is_some() { &["namespace"] } else { &["using", "namespace"] };
        for &keyword in keywords {
            if !matches!(lex.next().kind, TokKind::Identifier(s) if symbols.as_str(s) == keyword) {
                return Err(bad);
            }
        }
        if let Some((_, name)) = alias
            && (lex.next().span != name || lex.next().kind != TokKind::Punct(Punct::Equal))
        {
            return Err(bad);
        }
        if let Some(colon) = path.global_colon {
            let token = lex.next();
            if token.kind != TokKind::Punct(Punct::ColonColon) || token.span.lo != colon {
                return Err(bad);
            }
        }
        for part in &path.qualifier {
            if lex.next().span != refs.get(part.reference).range
                || lex.next().kind != TokKind::Punct(Punct::ColonColon)
            {
                return Err(bad);
            }
        }
        if lex.next().span != refs.get(path.terminal.reference).range || !lex.next().is_eof() {
            return Err(bad);
        }
        Ok(())
    }

    fn alias_dependencies(
        &self,
        path: &NamespacePath,
        resolved: &mut FxHashMap<DeclId, DeclId>,
    ) -> Result<Vec<NamespaceAliasDependency>, Error> {
        let ast = self.ast;
        let mut pending = path.alias_declarations().collect::<Vec<_>>();
        let mut seen = FxHashSet::default();
        let mut aliases = Vec::new();
        while let Some(decl) = pending.pop() {
            if !seen.insert(decl) {
                continue;
            }
            let at = ast.decls.get(decl).loc();
            let bad = Error::UnprovenAlias(decl);
            let extent = *ast.decl_extent(decl).filter(|e| e.name.lo == at).ok_or(bad)?;
            if !self.file_span(extent.full) || !self.file_span(extent.name) {
                return Err(bad);
            }
            let source_key = source_key(self.sm, extent.name).ok_or(bad)?;
            let site = self.source_stream(extent.full.lo).ok_or(bad)?;
            let target = self.alias_targets.get(&decl).copied().flatten().ok_or(bad)?;
            let row = self.reference(target).ok_or(bad)?;
            let path = self.lookup_path(decl, target, row, site, resolved)?;
            if ast.using_target(decl).map(|d| ast.first(d))
                != Some(ast.first(path.terminal.written))
            {
                return Err(bad);
            }
            self.check_spelling(site.loc, &path, Some((decl, extent.name)))?;
            let containing_opening = self.containing_opening(decl, extent)?;
            pending.extend(path.alias_declarations());
            aliases.push(NamespaceAliasDependency {
                declaration: decl,
                extent,
                source_key,
                containing_opening,
                global_colon: path.global_colon,
                qualifier: path.qualifier,
                target: path.terminal,
            });
        }
        Ok(aliases)
    }

    fn containing_opening(
        &self,
        alias: DeclId,
        extent: DeclExtent,
    ) -> Result<Option<NamespaceOpening>, Error> {
        let ast = self.ast;
        let bad = Error::UnprovenAlias(alias);
        let scope =
            std::iter::successors(ast.decls.lexical_ctx(alias), |&ctx| ast.decls.lexical_ctx(ctx))
                .find(|&ctx| {
                    matches!(
                        ast.decls.get(ctx).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    )
                })
                .ok_or(bad)?;
        if scope == ast.tu {
            return Ok(None);
        }
        let opening = self.namespace_opening(scope, ast.namespace_def(scope))?;
        let end = opening.definition.rbrace.ok_or(bad)?;
        if !is_before_in_tu(self.sm, opening.definition.lbrace, extent.full.lo)
            || (end != extent.full.hi && !is_before_in_tu(self.sm, extent.full.hi, end))
        {
            return Err(bad);
        }
        Ok(Some(opening))
    }

    fn named_openings(
        &self,
        reference: WrittenRefId,
        row: &WrittenRef,
        site: SourceStream,
        resolved: &mut FxHashMap<DeclId, DeclId>,
    ) -> Result<WrittenNamespaceOpenings, Error> {
        if row.range.lo.is_macro() || row.range.hi.is_macro() {
            return Err(Error::MacroSpelling);
        }
        if !self.file_span(row.range)
            || row.flags & (REF_DEPENDENT | REF_INEXACT | REF_UNRESOLVED) != 0
        {
            return Err(Error::UnresolvedNamespace(reference));
        }
        let written = row.entity.ok_or(Error::UnresolvedNamespace(reference))?;
        let namespace = self
            .resolve_namespace(written, resolved)
            .ok_or(Error::UnsupportedQualifier(reference))?;
        let mut openings = Vec::new();
        for &id in self.namespaces.get(&namespace).into_iter().flatten() {
            let definition = self.ast.namespace_def(id);
            let point = definition.map_or_else(
                || self.ast.decls.get(id).loc(),
                |def| def.name.map_or(def.lbrace, |name| name.lo),
            );
            if !self.visible_before(id, point, site).ok_or(Error::UnprovenVisibility(id))? {
                continue;
            }
            openings.push(self.namespace_opening(id, definition)?);
        }
        if openings.is_empty() {
            return Err(Error::NoReachableOpening(namespace));
        }
        let mut alias_declarations = Vec::new();
        let ast = self.ast;
        if ast.decls.get(written).kind() == DeclKind::NamespaceAlias {
            // An alias in a single-statement block has no compound parent
            // and is the only declaration in that block.
            let candidates = alias_key(ast, &self.alias_blocks, written)
                .and_then(|key| self.alias_declarations.get(&key))
                .map_or(std::slice::from_ref(&written), Vec::as_slice);
            for &alias in candidates {
                let bad = Error::UnprovenAlias(alias);
                let at = ast.decls.get(alias).loc();
                if self.visible_before(alias, at, site).ok_or(bad)? {
                    if self.resolve_namespace(alias, resolved) != Some(namespace) {
                        return Err(bad);
                    }
                    alias_declarations.push(alias);
                }
            }
            if !alias_declarations.contains(&written) {
                return Err(Error::UnprovenAlias(written));
            }
        }
        Ok(WrittenNamespaceOpenings { reference, written, namespace, openings, alias_declarations })
    }

    fn resolve_namespace(
        &self,
        decl: DeclId,
        cache: &mut FxHashMap<DeclId, DeclId>,
    ) -> Option<DeclId> {
        let ast = self.ast;
        match ast.decls.get(decl).kind() {
            DeclKind::Namespace => return Some(ast.first(decl)),
            DeclKind::NamespaceAlias => {}
            _ => return None,
        }
        if let Some(&ns) = cache.get(&decl) {
            return Some(ns);
        }
        let mut chain = vec![decl];
        let ns = ast.alias_chain(decl).find_map(|target| match ast.decls.get(target).kind() {
            DeclKind::Namespace => Some(ast.first(target)),
            DeclKind::NamespaceAlias => cache.get(&target).copied().or_else(|| {
                chain.push(target);
                None
            }),
            _ => None,
        })?;
        cache.extend(chain.into_iter().map(|alias| (alias, ns)));
        Some(ns)
    }

    fn namespace_opening(
        &self,
        id: DeclId,
        definition: Option<NamespaceDef>,
    ) -> Result<NamespaceOpening, Error> {
        let definition = definition.ok_or(Error::MissingOpeningExtent(id))?;
        let extent = *self.ast.decl_extent(id).ok_or(Error::MissingOpeningExtent(id))?;
        let point = definition.name.map_or(definition.lbrace, |name| name.lo);
        if [definition.namespace_kw, definition.lbrace, point].into_iter().any(Loc::is_macro)
            || definition.inline_kw.is_some_and(Loc::is_macro)
            || definition.rbrace.is_some_and(Loc::is_macro)
        {
            return Err(Error::MacroOpening(id));
        }
        // For a single component, all structural header tokens were
        // checked above. The parser's broader flag can also be set
        // by the attribute tokens between them.
        let attribute_header = definition.component_count == 1
            && definition.has_attrs
            && [definition.namespace_kw, point, definition.lbrace]
                .into_iter()
                .chain(definition.inline_kw)
                .all(|loc| {
                    loc < extent.full.hi
                        && self.sm.same_entry_distance(extent.full.lo, loc).is_some()
                });
        if definition.not_spelled && !attribute_header
            || definition.rbrace.is_none()
            || !self.file_span(extent.full)
        {
            return Err(Error::MissingOpeningExtent(id));
        }
        Ok(NamespaceOpening { definition, extent })
    }

    fn file_span(&self, span: Span) -> bool {
        span.lo.is_file() && self.sm.same_entry_distance(span.lo, span.hi).is_some_and(|n| n > 0)
    }

    fn visible_before(&self, decl: DeclId, loc: Loc, site: SourceStream) -> Option<bool> {
        let loc = self.sm.expansion_loc(loc);
        let owner = self.ast.modules.owner(decl);
        if owner.unit == 0 {
            return self.source_before(loc, site);
        }
        let unit = self.ast.modules.units.get(usize::from(owner.unit))?;
        let (file, _) = self.sm.offset_of(loc)?;
        // A file buffer can be shared by several images, so membership
        // by file alone cannot establish which import carried this opening.
        let anchors = self.images.get(unit.key.as_str())?;
        let reachable = !unit.kind.is_named() || (owner.purview && owner.exported);
        let mut later = false;
        let mut unproved = false;
        for anchor in anchors.iter().filter(|anchor| anchor.files.contains(&file)) {
            match self.source_before(anchor.at, site) {
                Some(true) => {
                    return (reachable && !self.ast.modules.is_merged_into_main(decl))
                        .then_some(true);
                }
                Some(false) => later = true,
                None => unproved = true,
            }
        }
        (later && !unproved).then_some(false)
    }

    fn source_before(&self, from: Loc, to: SourceStream) -> Option<bool> {
        let from = self.source_stream(from)?;
        if from.root == to.root || (!from.prefix && !to.prefix && from.builtin != to.builtin) {
            return Some(is_before_in_tu(self.sm, from.loc, to.loc));
        }
        // The native PCH explicitly identifies the restored input prefix.
        // Its source manager can contain several independent roots.
        if from.prefix != to.prefix {
            return Some(from.prefix);
        }
        None
    }

    fn source_stream(&self, loc: Loc) -> Option<SourceStream> {
        let prefix = self.sm.is_snapshot_prefix_loc(loc);
        let mut at = loc;
        // Stop at a real root, including on malformed include cycles.
        for _ in 0..128 {
            let (root, _) = self.sm.entry_bounds(at)?;
            let context = self.pp.inclusion_of(self.sm, at);
            let parent = self.sm.include_loc(at);
            if parent.is_valid() {
                // A replayed module unit can have an import as its source
                // parent. Only recorded textual inclusions share a stream.
                if !matches!(context, IncContext::Inclusion(i) if self.pp.inc(i).kind != IncKind::HeaderImport)
                {
                    return None;
                }
                at = parent;
                continue;
            }
            let builtin = context == IncContext::Builtin;
            if prefix || builtin || context == IncContext::Main {
                return Some(SourceStream { loc, root, builtin, prefix });
            }
            break;
        }
        None
    }
}

struct NamespacePath {
    global_colon: Option<Loc>,
    qualifier: Vec<WrittenNamespaceOpenings>,
    terminal: WrittenNamespaceOpenings,
}

impl NamespacePath {
    fn components(&self) -> impl Iterator<Item = &WrittenNamespaceOpenings> {
        self.qualifier.iter().chain(std::iter::once(&self.terminal))
    }

    fn alias_declarations(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.components().flat_map(|part| part.alias_declarations.iter().copied())
    }
}

fn source_key(sm: &SourceManager, span: Span) -> Option<(FileIdentity, Range<u32>)> {
    let (file, lo, hi) = sm.editable_file_range(span)?;
    Some((file_identity_in_sm(sm, file)?, lo..hi))
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum AliasScope {
    Namespace(DeclId),
    Block(StmtId),
}

fn alias_key(
    ast: &Ast,
    blocks: &FxHashMap<DeclId, StmtId>,
    alias: DeclId,
) -> Option<(AliasScope, DeclName)> {
    let decl = ast.decls.get(alias);
    let ctx = ast.redecl_context(decl.ctx()?);
    let scope = match ast.decls.get(ctx).kind() {
        DeclKind::TranslationUnit | DeclKind::Namespace => AliasScope::Namespace(ast.first(ctx)),
        _ => AliasScope::Block(*blocks.get(&alias)?),
    };
    Some((scope, decl.name()))
}

fn block_aliases(ast: &Ast) -> FxHashMap<DeclId, StmtId> {
    let mut blocks = FxHashMap::default();
    let stmts = &ast.stmts;
    for block in (1..=stmts.len() as u32).map(StmtId::new) {
        if stmts.get(block).kind() != StmtKind::CompoundStmt {
            continue;
        }
        for mut stmt in ast.lists.iter(stmts.compound_body(block)) {
            // Labels and attributes preserve the containing block. A
            // substatement with its own scope cannot redeclare the alias.
            loop {
                stmt = match stmts.get(stmt).kind() {
                    StmtKind::LabelStmt | StmtKind::AttributedStmt => stmts.sub_stmt(stmt),
                    StmtKind::CaseStmt => stmts.case_data(stmt).sub,
                    StmtKind::DefaultStmt => stmts.default_sub(stmt),
                    _ => break,
                };
            }
            if stmts.get(stmt).kind() == StmtKind::DeclStmt {
                for decl in ast.lists.iter(stmts.decl_stmt_decls(stmt)) {
                    if ast.decls.get(decl).kind() == DeclKind::NamespaceAlias {
                        blocks.insert(decl, block);
                    }
                }
            }
        }
    }
    blocks
}

#[derive(Clone, Copy)]
struct SourceStream {
    loc: Loc,
    root: Loc,
    builtin: bool,
    prefix: bool,
}
