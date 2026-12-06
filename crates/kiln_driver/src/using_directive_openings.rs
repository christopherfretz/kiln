//! Exact lexical openings named by a written namespace using-directive.

use std::ops::Range;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::decl_extents::{DeclExtent, NamespaceDef};
use kiln_ast::exact_map::{FileIdentity, file_identity_in_sm, is_before_in_tu};
use kiln_ast::ids::DeclId;
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, RefRole, WrittenRef, WrittenRefId,
};
use kiln_lex::{Lexer, Punct, TokKind};
use kiln_pp::{ImageUnit, IncContext, IncKind, PpRecord, RecordFlags};
use kiln_source::fx::FxHashMap;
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
        let (file, lo, hi) = sm.editable_file_range(self.definition.name?)?;
        Some((file_identity_in_sm(sm, file)?, lo..hi))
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
    images: FxHashMap<&'a str, Vec<&'a ImageUnit>>,
}

use UsingDirectiveOpeningError as Error;

impl<'a> UsingDirectiveOpeningIndex<'a> {
    /// Indexes the translation unit's namespace declarations and image origins.
    pub fn new(ast: &'a Ast, sm: &'a SourceManager, pp: &'a PpRecord) -> Self {
        let mut namespaces: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for id in ast.decls.ids() {
            let decl = ast.decls.get(id);
            if decl.kind() == DeclKind::Namespace && !decl.flags().contains(DeclFlags::IMPLICIT) {
                namespaces.entry(ast.first(id)).or_default().push(id);
            }
        }
        let mut images: FxHashMap<_, Vec<_>> = FxHashMap::default();
        for image in pp.images() {
            images.entry(image.module.as_ref()).or_default().push(image);
        }
        Self { ast, sm, pp, namespaces, images }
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
        let nominated = self.named_openings(id, row, site)?;
        let target = self.ast.using_target(directive).map(|ns| self.ast.first(ns));
        if target != Some(nominated.namespace) {
            return Err(Error::UnresolvedNamespace(id));
        }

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
                        part < current && r.role == RefRole::Nns && r.enclosing == Some(directive)
                    });
                    let row = row.ok_or(Error::UnsupportedQualifier(part))?;
                    qualifier.push(self.named_openings(part, row, site)?);
                    current = part;
                    link = row.qualifier.link();
                }
            }
        };
        qualifier.reverse();
        self.check_spelling(site.loc, global_colon, &qualifier, &nominated)?;
        self.check_lookup_path(directive, global_colon, &qualifier, &nominated)?;
        Ok(UsingDirectiveOpenings { directive, global_colon, qualifier, nominated })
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

    fn check_lookup_path(
        &self,
        directive: DeclId,
        global_colon: Option<Loc>,
        qualifier: &[WrittenNamespaceOpenings],
        nominated: &WrittenNamespaceOpenings,
    ) -> Result<(), Error> {
        let ast = self.ast;
        let scope_key = |ctx| ast.primary_context(ast.redecl_context(ctx));
        let mut scope = global_colon.map(|_| ast.tu);
        for part in qualifier.iter().chain(std::iter::once(nominated)) {
            // An alias is found where it is declared. The next component
            // is looked up in the namespace the alias denotes.
            let parent = ast.decls.get(part.written).ctx().map(scope_key);
            let direct = if let Some(scope) = scope {
                parent == Some(scope)
            } else {
                std::iter::successors(ast.decls.get(directive).ctx(), |&ctx| {
                    ast.decls.get(ctx).ctx()
                })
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
        global_colon: Option<Loc>,
        qualifier: &[WrittenNamespaceOpenings],
        nominated: &WrittenNamespaceOpenings,
    ) -> Result<(), Error> {
        let refs = &self.ast.written_refs;
        let end = refs.get(nominated.reference).range.hi;
        let bad = Error::UnsupportedDirectiveSpelling;
        let (file, begin, end) = self.sm.editable_file_range(Span::new(site, end)).ok_or(bad)?;
        let (base, _) = self.sm.entry_bounds(site).ok_or(bad)?;
        let opts = self.ast.placement_lex_options.ok_or(bad)?;
        let symbols = self.ast.symbols();
        let mut lex = Lexer::new_in_range(self.sm, symbols, file, begin..end, base, opts);
        lex.set_keep_comments(false);
        for keyword in ["using", "namespace"] {
            if !matches!(lex.next().kind, TokKind::Identifier(s) if symbols.as_str(s) == keyword) {
                return Err(bad);
            }
        }
        if let Some(colon) = global_colon {
            let token = lex.next();
            if token.kind != TokKind::Punct(Punct::ColonColon) || token.span.lo != colon {
                return Err(bad);
            }
        }
        for part in qualifier {
            if lex.next().span != refs.get(part.reference).range
                || lex.next().kind != TokKind::Punct(Punct::ColonColon)
            {
                return Err(bad);
            }
        }
        if lex.next().span != refs.get(nominated.reference).range || !lex.next().is_eof() {
            return Err(bad);
        }
        Ok(())
    }

    fn named_openings(
        &self,
        reference: WrittenRefId,
        row: &WrittenRef,
        site: SourceStream,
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
        let resolved = self.ast.resolve_alias(written);
        if self.ast.decls.get(resolved).kind() != DeclKind::Namespace {
            return Err(Error::UnsupportedQualifier(reference));
        }
        let namespace = self.ast.first(resolved);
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
            let definition = definition.ok_or(Error::MissingOpeningExtent(id))?;
            let extent = *self.ast.decl_extent(id).ok_or(Error::MissingOpeningExtent(id))?;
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
            openings.push(NamespaceOpening { definition, extent });
        }
        if openings.is_empty() {
            return Err(Error::NoReachableOpening(namespace));
        }
        Ok(WrittenNamespaceOpenings { reference, written, namespace, openings })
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

#[derive(Clone, Copy)]
struct SourceStream {
    loc: Loc,
    root: Loc,
    builtin: bool,
    prefix: bool,
}
