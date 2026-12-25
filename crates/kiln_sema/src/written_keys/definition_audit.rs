//! The debug-only audit of the class definitions a key reads (spec/ast.md
//! §18.14.11, WP-5834).
//!
//! A certified key has an edge to every class it read the definition of. The
//! gates that add the edges are all in one function
//! ([`Sema::late_class_read`]); a new place that looks a definition up and
//! passes none of them would certify a key wrongly. So under
//! written-reference verification every lookup
//! ([`kiln_ast::Ast::definition`]) made while a key's scope is the innermost
//! holder is logged with its place in kiln's source, and at the end of the
//! unit each class has to be one that passed the gate there, or one that such
//! a class is made of: a base, a field, a class its declaration read.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits};
use kiln_ast::ids::DeclId;
use kiln_ast::trait_read_audit as audit;
use kiln_ast::written_refs::{ClassReader, SubstKeyId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// How many lookups that passed no gate one unit reports.
const MAX_REPORTS: usize = 200;

/// What keeps edges to the definitions it read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Reader {
    Key(SubstKeyId),
    /// The extent of an entity (a first declaration).
    Extent(DeclId),
}

/// A reader, the classes that passed the gate while it was the innermost one
/// (as first declarations), and those it looked up without, each with the
/// place.
pub(super) type Ungated = (Reader, BTreeSet<DeclId>, Vec<(DeclId, String)>);

impl Sema<'_, '_> {
    /// The innermost key scope opened.
    pub(super) fn audit_key_opens(&self) {
        if self.key_scopes.verified_inst_patterns.is_some()
            && let Some(s) = self.key_scopes.scopes.last()
        {
            audit::open_holder(audit::Holder::Key(s.serial), None);
        }
    }

    /// Extent `serial` of `entity` opened: what it looks up is not the key's
    /// around it.
    pub(super) fn audit_extent_opens(&self, serial: u32, entity: DeclId) {
        if self.key_scopes.verified_inst_patterns.is_some() {
            audit::open_holder(audit::Holder::Extent(serial), Some(entity));
        }
    }

    /// Extent `serial` closed.
    pub(super) fn audit_extent_closes(&mut self, serial: u32) {
        let reads = audit::close_holder(audit::Holder::Extent(serial));
        // What a namespace's extent reads belongs to the declarations in it.
        if let Some(entity) = reads.entity
            && !matches!(
                self.kind_of(entity),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            )
        {
            self.note_ungated(Reader::Extent(entity), reads);
        }
    }

    /// Key scope `serial` closed as `key`; without one its reads are those of
    /// the holder around it.
    pub(super) fn audit_key_closes(&mut self, serial: u32, key: Option<SubstKeyId>) {
        let _quiet = kiln_ast::ast::audit_quiet();
        let reads = audit::close_holder(audit::Holder::Key(serial));
        let Some(key) = key else {
            audit::pass_to_holder(reads);
            return;
        };
        self.note_ungated(Reader::Key(key), reads);
    }

    /// Keeps what `reader` looked up without the gate.
    fn note_ungated(&mut self, reader: Reader, reads: audit::HolderReads) {
        // What a class built from a declaration image reads is in the image,
        // from the unit that made it and with its audit; the build itself
        // records no wait ([`Sema::late_recording`]).
        if self.key_scopes.image_builds != 0 {
            return;
        }
        let _quiet = kiln_ast::ast::audit_quiet();
        let mut past: Vec<(DeclId, String)> = Vec::new();
        for (d, at) in reads.lookups {
            let first = self.ast.first(d);
            let class = self.ast.decls.get(first).kind() == DeclKind::CXXRecord;
            if class && !reads.gated.contains(&first) {
                past.push((first, format!("{}:{}", at.file(), at.line())));
            }
        }
        if !past.is_empty() {
            self.key_scopes.ungated_lookups.push((reader, reads.gated, past));
        }
    }

    /// `classes` with their bases, the classes of their fields and those their
    /// declarations read, however deep: an edge to a class leads to these.
    fn made_of(&self, classes: impl IntoIterator<Item = DeclId>) -> FxHashSet<DeclId> {
        let types = &self.ast.types;
        let mut out: FxHashSet<DeclId> = FxHashSet::default();
        let mut work: Vec<DeclId> = classes.into_iter().collect();
        while let Some(c) = work.pop() {
            if !out.insert(c) {
                continue;
            }
            work.extend(self.ast.written_refs.class_reads(ClassReader::Declaration(c)));
            if self.ast.decls.get(c).kind() != DeclKind::CXXRecord {
                continue;
            }
            let Some(def) = self.ast.definition(c) else { continue };
            let mut part = |q| work.extend(self.subobject_class(types.canonical(q)));
            self.ast.decls.bases(def, &self.ast.lists).for_each(|b| part(b.ty));
            self.ast
                .members(def)
                .filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field)
                .filter_map(|m| self.ast.decls.get(m).ty())
                .for_each(part);
        }
        out
    }

    /// The classes that the record of `reader` leads to: those on the lists
    /// of the reader and of the keys it relies on, those that the rows name or
    /// name a member of, and those of the declarations that the rows name. The
    /// rows of a key's template are among them. A
    /// class that a row alone leads to counts without a miss of its own only:
    /// the row shows another definition, but charges nobody.
    fn led_to(
        &self,
        reader: Reader,
        gated: &BTreeSet<DeclId>,
        rows: &FxHashMap<Loc, Vec<DeclId>>,
    ) -> FxHashSet<DeclId> {
        /// How many readers one search looks at.
        const MAX_READERS: usize = 20_000;
        let refs = &self.ast.written_refs;
        let mut classes: Vec<DeclId> = gated.iter().copied().collect();
        let mut seen: FxHashSet<Reader> = FxHashSet::default();
        let mut work = vec![reader];
        while let Some(at) = work.pop() {
            if seen.len() == MAX_READERS || !seen.insert(at) {
                continue;
            }
            let mut named: Vec<DeclId> = Vec::new();
            match at {
                Reader::Key(key) => {
                    let listed = refs.class_reads(ClassReader::Key(key));
                    work.extend(self.matches_of(listed));
                    classes.extend(listed);
                    let relied = refs.subst_delegations(key).iter();
                    work.extend(
                        relied.filter_map(|&d| refs.subst_delegation_key(d)).map(Reader::Key),
                    );
                    named.extend(refs.subst_rows(key).iter().filter_map(|r| r.entity));
                    // The rows of the template say what does not depend on the
                    // arguments.
                    let template = refs.subst_key(key).delegation().template;
                    work.push(Reader::Extent(self.ast.first(template)));
                }
                Reader::Extent(d) => {
                    for part in [
                        ClassReader::Declaration(d),
                        ClassReader::ExceptionSpec(d),
                        ClassReader::Body(d),
                    ] {
                        let listed = refs.class_reads(part);
                        work.extend(self.matches_of(listed));
                        classes.extend(listed);
                    }
                    // A specialization has the position of its pattern, whose
                    // rows it has.
                    named.extend(rows.get(&self.ast.decls.get(d).loc()).into_iter().flatten());
                }
            }
            for e in named {
                let e = self.ast.first(e);
                work.push(Reader::Extent(e));
                for c in self.around(e) {
                    if self.ast.decls.get(c).kind() == DeclKind::CXXRecord
                        && !self.templ.extent_miss.contains(&c)
                    {
                        classes.push(c);
                    }
                }
            }
        }
        self.made_of(classes)
    }

    /// The keys of the matches that selected the definitions of `classes`. A
    /// class can be complete before the key that lists it begins, and the key
    /// then has no delegation to them; a reader finds them by their name.
    fn matches_of(&self, classes: &[DeclId]) -> Vec<Reader> {
        classes.iter().flat_map(|&c| self.committed_partial_keys(c)).map(Reader::Key).collect()
    }

    /// `d` and the declarations around it, as first declarations.
    fn around(&self, d: DeclId) -> Vec<DeclId> {
        let mut out = vec![d];
        // A friend is written in a class it is no member of.
        let mut at = d;
        if let Some(lexical) = self.ast.decls.lexical_ctx(d) {
            out.push(self.ast.first(lexical));
        }
        while let Some(up) = self.ast.decls.get(at).ctx()
            && out.len() < 64
            && up != at
        {
            out.push(self.ast.first(up));
            at = up;
        }
        out
    }

    /// Reports the classes that a certified key, or a declaration without a
    /// miss, looked up without the gate, as
    /// `drv_verify_written_refs` errors.
    pub(crate) fn report_ungated_lookups(&self) {
        let _quiet = kiln_ast::ast::audit_quiet();
        if self.key_scopes.ungated_lookups.is_empty() {
            return;
        }
        let refs = &self.ast.written_refs;
        let certified = refs.subst_certified(&self.ast);
        let mut places: BTreeSet<&str> = BTreeSet::new();
        // What the rows of each declaration name.
        let index: OnceCell<FxHashMap<Loc, Vec<DeclId>>> = OnceCell::new();
        let rows = || {
            index.get_or_init(|| {
                let mut index: FxHashMap<Loc, Vec<DeclId>> = FxHashMap::default();
                for (_, r) in refs.iter() {
                    if let (Some(d), Some(e)) = (r.enclosing, r.entity) {
                        let at = self.ast.decls.get(self.ast.first(d)).loc();
                        index.entry(at).or_default().push(e);
                    }
                }
                index
            })
        };
        for &(reader, ref gated, ref past) in &self.key_scopes.ungated_lookups {
            // An extent with a miss charges what reads its entity anyway, and
            // reads the entity itself and the classes around it.
            let (missed, own) = match reader {
                Reader::Key(key) => {
                    (!certified.get(key.index()).copied().unwrap_or(false), Vec::new())
                }
                Reader::Extent(d) => (self.templ.extent_miss.contains(&d), self.around(d)),
            };
            if missed {
                continue;
            }
            let recorded = self.made_of(gated.iter().copied().chain(own));
            let mut led_to: Option<FxHashSet<DeclId>> = None;
            for (d, at) in past {
                let def = self.ast.definition(*d);
                let needs_record = def.map_or_else(
                    || {
                        self.ast.spec_info(*d).is_some()
                            && !self.ast.decls.get(*d).has(DeclFlags::DEPENDENT_CTX)
                    },
                    |x| {
                        !self.ast.decls.get(x).has(DeclFlags::DEPENDENT_CTX)
                            && refs.class_needs_record(&self.ast, *d)
                    },
                );
                let undefined = if def.is_none() { " (never defined)" } else { "" };
                // A closure is written in the declaration that has it, and no
                // specialization of it exists.
                let closure = def.and_then(|x| self.ast.decls.record(x));
                if !needs_record
                    || closure.is_some_and(|x| x.defn.contains(DefinitionBits::LAMBDA))
                    || recorded.contains(d)
                    || led_to.get_or_insert_with(|| self.led_to(reader, gated, rows())).contains(d)
                    || places.len() == MAX_REPORTS
                    || !places.insert(at)
                {
                    continue;
                }
                let (what, d_of) = match reader {
                    Reader::Key(key) => {
                        let key = refs.subst_key(key).delegation();
                        (format!("a certified key ({:?})", key.kind), key.template)
                    }
                    Reader::Extent(d) => ("a declaration without a miss".to_owned(), d),
                };
                let msg = format!(
                    "{what} of '{}' looked up the definition of '{}'{undefined} at {at} past the gate",
                    self.decl_name(d_of),
                    self.decl_name(*d),
                );
                self.diag(DiagId::drv_verify_written_refs, Loc::INVALID).arg(msg).emit(self.diags);
            }
        }
    }
}
