//! Which classes the reader of a definition names itself (spec/ast.md
//! §18.14.11, WP-6465).
//!
//! The list of the definitions a key or an entity read
//! ([`Sema::list_class_reads`](crate::Sema)) has every class that a template
//! has a say in. A class written outside templates, made from none, changes
//! only by an edit of its own definition. A reader that names it leads a
//! consumer there without the list; for one that does not (an overload
//! candidate that lost has a parameter of the class), the list is the only
//! record.

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, PayloadClass};
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{ClassReader, WrittenRefs};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// How many definitions [`Sema::name_definition_closure`] follows.
const MAX_CLOSURE: u32 = 1024;

impl Sema<'_, '_> {
    /// Removes from each of `lists` the classes that no template has a say in
    /// and that the reader names itself: in its header (with the scopes
    /// around what that names), in its rows, or in the definition of a class
    /// it names ([`Self::name_definition_closure`]).
    pub(super) fn drop_named_classes(&self, lists: &mut [(ClassReader, Vec<DeclId>)]) {
        let refs = &self.ast.written_refs;
        let mut open: FxHashMap<DeclId, bool> = FxHashMap::default();
        let mut open = |c| *open.entry(c).or_insert_with(|| refs.class_needs_record(&self.ast, c));
        // The entities with such a class on their list, and what their rows
        // name.
        let mut rows: FxHashMap<DeclId, FxHashSet<DeclId>> = FxHashMap::default();
        let entity = |reader| match reader {
            ClassReader::Key(_) => None,
            ClassReader::Declaration(d) | ClassReader::ExceptionSpec(d) | ClassReader::Body(d) => {
                Some(self.ast.first(d))
            }
        };
        for (reader, reads) in lists.iter() {
            if let Some(d) = entity(*reader)
                && !reads.iter().all(|&c| open(c))
            {
                let _ = rows.entry(d).or_default();
            }
        }
        if !rows.is_empty() {
            for (_, r) in (0..refs.spec_len_raw()).filter_map(|i| refs.spec_id_at(i)) {
                if let Some(named) = rows.get_mut(&self.ast.first(r.spec)) {
                    self.name_with_scopes([r.entity, r.found, r.naming_class], named);
                }
            }
            for (_, r) in (0..refs.token_less_len_raw()).filter_map(|i| refs.token_less_id_at(i)) {
                if let Some(d) = r.spec.or(r.holder)
                    && let Some(named) = rows.get_mut(&self.ast.first(d))
                {
                    self.name_with_scopes([r.entity, r.found, None], named);
                }
            }
        }
        for (reader, reads) in lists {
            if reads.iter().all(|&c| open(c)) {
                continue;
            }
            let mut named = match *reader {
                ClassReader::Key(k) => {
                    let key = refs.subst_key(k);
                    let mut named =
                        WrittenRefs::header_decls(&self.ast, key.template, Some(key.args));
                    for r in refs.subst_rows(k) {
                        self.name_with_scopes([r.entity, r.found, r.naming_class], &mut named);
                    }
                    named
                }
                ClassReader::Declaration(d)
                | ClassReader::ExceptionSpec(d)
                | ClassReader::Body(d) => {
                    let mut named = WrittenRefs::header_decls(&self.ast, d, None);
                    named.extend(rows.get(&self.ast.first(d)).into_iter().flatten().copied());
                    named
                }
            };
            reads.retain(|&c| open(c) || !named.contains(&c));
            if !reads.iter().all(|&c| open(c)) {
                self.name_definition_closure(&mut named);
                reads.retain(|&c| open(c) || !named.contains(&c));
            }
        }
    }

    /// Adds the closure of the definitions of the classes in `named`: their
    /// bases and the types of their non-static data members, through arrays,
    /// and so on through those (spec/ast.md §18.14.11). A pointer, reference
    /// or pointer-to-member member reads no definition. The definition of an
    /// instantiated class is not followed: a record names it by its name
    /// only. Bounded; a class past the bound stays unnamed.
    fn name_definition_closure(&self, named: &mut FxHashSet<DeclId>) {
        let ast = &self.ast;
        let mut work: Vec<DeclId> = named.iter().copied().collect();
        let mut steps = 0;
        while let Some(d) = work.pop() {
            if ast.decls.get(d).kind().payload() != PayloadClass::Record
                || self.is_instantiated_class(d)
            {
                continue;
            }
            let Some(def) = ast.definition_unaudited(d) else { continue };
            steps += 1;
            if steps > MAX_CLOSURE {
                return;
            }
            let bases = ast.decls.bases(def, &ast.lists).map(|b| b.ty);
            let fields = ast.decls.members(def).filter_map(|m| {
                let n = ast.decls.get(m);
                (n.kind() == DeclKind::Field).then(|| n.ty()).flatten()
            });
            for ty in bases.chain(fields) {
                if let Some(c) = ast.types.as_record(self.base_element(ty)) {
                    let c = ast.first(c);
                    if named.insert(c) {
                        work.push(c);
                    }
                }
            }
        }
    }

    /// Whether the definition of class `c` is the result of a substitution:
    /// a specialization that is not an explicit one, or a class in it.
    fn is_instantiated_class(&self, c: DeclId) -> bool {
        let ast = &self.ast;
        if let Some((_, i)) = ast.spec_info(c) {
            return i.kind != SpecKind::ExplicitSpecialization;
        }
        if let Some((_, i)) = ast.member_spec_info(c) {
            return i.kind != SpecKind::ExplicitSpecialization;
        }
        ast.instantiated_from(c).is_some()
    }

    /// Adds the declarations of a row, each with the scopes around it.
    fn name_with_scopes(&self, decls: [Option<DeclId>; 3], named: &mut FxHashSet<DeclId>) {
        for d in decls.into_iter().flatten() {
            let mut cur = Some(self.ast.strip_shadow(d));
            while let Some(d) = cur {
                if matches!(self.kind_of(d), DeclKind::Namespace | DeclKind::TranslationUnit)
                    || !named.insert(self.ast.first(d))
                {
                    break;
                }
                cur = self.ast.decls.get(d).ctx();
            }
        }
    }
}
