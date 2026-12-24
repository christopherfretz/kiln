//! The class definitions a key or an entity read (spec/ast.md §18.14.11,
//! WP-5834).
//!
//! A trait, an exception specification, a conversion or an initialization
//! can read a class that no row of its holder names: `noexcept(T())` with
//! `Y<int>` for `T` depends on the constructor that `Y`'s specialization
//! declares, and the key names only its own arguments. The list says which
//! definitions were read, so that a consumer goes on to the rows those hold
//! (`in=` the class). Sema fills it at the end of the unit from its graph of
//! waits, which snapshots and images carry; the list itself is not carried.

use std::fmt::Write as _;

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::ids::DeclId;

use super::{SubstKeyId, WrittenRefs};

/// Who read a class definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClassReader {
    /// A committed key.
    Key(SubstKeyId),
    /// The declaration of an entity (or the definition of a class).
    Declaration(DeclId),
    /// The exception specification of a function.
    ExceptionSpec(DeclId),
    /// The body of a function.
    Body(DeclId),
}

/// The definitions read, by reader (transient: filled when the unit ends).
#[derive(Clone, Debug, Default)]
pub(super) struct ClassReads {
    lists: FxHashMap<ClassReader, Vec<DeclId>>,
    /// The keys charged for a definition with a miss of its own.
    missed: FxHashSet<SubstKeyId>,
}

impl WrittenRefs {
    /// The classes whose definitions `reader` read and that a template has a
    /// say in, each once: specializations, members of them, and classes
    /// written outside templates that are made from one. Complete when the
    /// unit has ended.
    pub fn class_reads(&self, reader: ClassReader) -> &[DeclId] {
        self.subst.class_reads.lists.get(&reader).map_or(&[], Vec::as_slice)
    }

    /// Whether key `id` was charged because a class definition it read has a
    /// miss of its own.
    pub fn missed_in_class(&self, id: SubstKeyId) -> bool {
        self.subst.class_reads.missed.contains(&id)
    }

    /// Whether a template has a say in the definition of class `d`, so that a
    /// read of it needs a record.
    pub fn class_needs_record(&self, ast: &crate::Ast, d: DeclId) -> bool {
        !super::subst::class_closed(ast, d)
    }

    /// Replaces every list of definitions read (the end of the unit).
    pub fn set_class_reads(&mut self, lists: Vec<(ClassReader, Vec<DeclId>)>) {
        self.subst.class_reads.lists = lists.into_iter().collect();
    }

    /// Notes that the charge of key `id` comes from a class definition.
    pub fn note_missed_in_class(&mut self, id: SubstKeyId) {
        self.subst.class_reads.missed.insert(id);
    }

    /// The lines of key `id`: `reads-class=<class>`, sorted, and for a charge
    /// that comes from one of them `miss-at=<pos> reason=miss-in-class`, the
    /// position that of the key's template.
    pub(super) fn dump_key_class_reads(
        &self,
        id: SubstKeyId,
        key: &str,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        body: &mut String,
    ) {
        for class in self.class_read_names(ClassReader::Key(id), ast, canon, pos) {
            let _ = writeln!(body, "keys  {key} reads-class={class}");
        }
        if self.missed_in_class(id) {
            let at = pos(ast.decls.get(self.subst_key(id).template).loc());
            let _ = writeln!(body, "keys  {key} miss-at={at} reason=miss-in-class");
        }
    }

    /// The block after the keys: `reads-class  in=<entity> part=<part>
    /// class=<class>` for every entity with a list, sorted.
    pub(super) fn dump_entity_class_reads(
        &self,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let mut lines = Vec::new();
        for &reader in self.subst.class_reads.lists.keys() {
            let (d, part) = match reader {
                ClassReader::Key(_) => continue,
                ClassReader::Declaration(d) => (d, "declaration"),
                ClassReader::ExceptionSpec(d) => (d, "noexcept"),
                ClassReader::Body(d) => (d, "body"),
            };
            let mut head = String::from("reads-class  in=");
            Self::write_spec_decl(d, ast, canon, pos, &mut head);
            for class in self.class_read_names(reader, ast, canon, pos) {
                lines.push(format!("{head} part={part} class={class}\n"));
            }
        }
        lines.sort();
        lines.dedup();
        out.extend(lines);
    }

    fn class_read_names(
        &self,
        reader: ClassReader,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
    ) -> Vec<String> {
        let mut names: Vec<String> = self
            .class_reads(reader)
            .iter()
            .map(|&d| {
                let mut s = String::new();
                Self::write_spec_decl(d, ast, canon, pos, &mut s);
                s
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }
}
