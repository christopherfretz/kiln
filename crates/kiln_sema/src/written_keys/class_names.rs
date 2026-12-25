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
        if kiln_ast::written_refs::trial_mode() == 0 {
            for (_, reads) in lists {
                reads.retain(|&c| open(c));
            }
            return;
        }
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
        let mut in_decl: FxHashMap<DeclId, FxHashSet<DeclId>> = FxHashMap::default();
        let mut in_body: FxHashMap<DeclId, FxHashSet<DeclId>> = FxHashMap::default();
        if !rows.is_empty() {
            for (_, r) in (0..refs.spec_len_raw()).filter_map(|i| refs.spec_id_at(i)) {
                if let Some(named) = rows.get_mut(&self.ast.first(r.spec)) {
                    self.name_with_scopes([r.entity, r.found, r.naming_class], named);
                }
            }
            if matches!(kiln_ast::written_refs::trial_mode(), 3 | 4) {
                self.trial_written_rows(lists, &mut in_decl, &mut in_body);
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
                    let part = match *reader {
                        ClassReader::Body(_) => Some(true),
                        ClassReader::Declaration(_) => Some(false),
                        _ => None,
                    };
                    if let Some(body) = part {
                        let from = if body { &in_body } else { &in_decl };
                        named.extend(from.get(&self.ast.first(d)).into_iter().flatten().copied());
                    }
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

    /// Measurement: what the written rows of each listed entity name, those in the body of a
    /// function (its member initializers included) apart.
    fn trial_written_rows(
        &self,
        lists: &[(ClassReader, Vec<DeclId>)],
        decl: &mut FxHashMap<DeclId, FxHashSet<DeclId>>,
        body: &mut FxHashMap<DeclId, FxHashSet<DeclId>>,
    ) {
        for (reader, _) in lists {
            match *reader {
                ClassReader::Declaration(d) => drop(decl.entry(self.ast.first(d)).or_default()),
                ClassReader::Body(d) => drop(body.entry(self.ast.first(d)).or_default()),
                _ => {}
            }
        }
        let mut begins: FxHashMap<DeclId, Option<kiln_source::Loc>> = FxHashMap::default();
        for (_, r) in self.ast.written_refs.iter() {
            let Some(d) = r.enclosing else { continue };
            let pattern = self.ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
            let begin = *begins.entry(pattern).or_insert_with(|| {
                let def = self.ast.definition(pattern).unwrap_or(pattern);
                let f = self.ast.decls.function(def)?;
                Some(self.stmt_begin_loc(f.body?))
            });
            let inside = r.role == kiln_ast::written_refs::RefRole::MemInit
                || begin.is_some_and(|b| r.range.lo >= b);
            // The operand of a member initializer stands before the body.
            let unsure = !inside
                && matches!(self.kind_of(pattern), DeclKind::CXXConstructor)
                && begin.is_some();
            if unsure {
                continue;
            }
            for d in [d, pattern] {
                let d = self.ast.first(d);
                if let Some(named) = if inside { body.get_mut(&d) } else { decl.get_mut(&d) } {
                    self.name_with_scopes([r.entity, r.found, None], named);
                }
            }
        }
    }

    /// Measurement: what the rows of each entity name, by the entity.
    pub(super) fn trial_index(&self) -> FxHashMap<DeclId, Vec<DeclId>> {
        let refs = &self.ast.written_refs;
        let mut out: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for (_, r) in refs.iter() {
            if let Some(d) = r.enclosing {
                let pattern = self.ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
                let e = [r.entity, r.found].into_iter().flatten();
                out.entry(self.ast.first(pattern)).or_default().extend(e);
            }
        }
        for (_, r) in (0..refs.spec_len_raw()).filter_map(|i| refs.spec_id_at(i)) {
            let e = [r.entity, r.found, r.naming_class].into_iter().flatten();
            out.entry(self.ast.first(r.spec)).or_default().extend(e);
        }
        for (_, r) in (0..refs.token_less_len_raw()).filter_map(|i| refs.token_less_id_at(i)) {
            if let Some(d) = r.spec.or(r.holder) {
                let e = [r.entity, r.found].into_iter().flatten();
                out.entry(self.ast.first(d)).or_default().extend(e);
            }
        }
        out
    }

    /// Measurement: the entities `reader` leads to by its header and rows.
    pub(super) fn trial_names(
        &self,
        reader: ClassReader,
        index: &FxHashMap<DeclId, Vec<DeclId>>,
    ) -> FxHashSet<DeclId> {
        let refs = &self.ast.written_refs;
        let mut named;
        let of = match reader {
            ClassReader::Key(k) => {
                let key = refs.subst_key(k);
                named = WrittenRefs::header_decls(&self.ast, key.template, Some(key.args));
                for r in refs.subst_rows(k) {
                    self.name_with_scopes([r.entity, r.found, r.naming_class], &mut named);
                }
                key.template
            }
            ClassReader::Declaration(d) | ClassReader::ExceptionSpec(d) | ClassReader::Body(d) => {
                named = WrittenRefs::header_decls(&self.ast, d, None);
                d
            }
        };
        let written = WrittenRefs::subst_written_decl(&self.ast, of);
        let pattern = self.ast.template_info(written).and_then(|t| t.pattern).unwrap_or(written);
        for d in [of, written, pattern] {
            for &e in index.get(&self.ast.first(d)).into_iter().flatten() {
                self.name_with_scopes([Some(e), None, None], &mut named);
            }
        }
        // What a row names is reached with the pattern that it is made from.
        let more: Vec<DeclId> =
            named.iter().map(|&d| WrittenRefs::subst_written_decl(&self.ast, d)).collect();
        named.extend(more.into_iter().map(|d| self.ast.first(d)));
        named
    }

    /// Measurement: whether the entity `d` of a fact is among `names`, or is a class on the
    /// reader's list so far, or a parameter of such a function.
    pub(super) fn trial_named(&self, d: DeclId, names: &FxHashSet<DeclId>, out: &[DeclId]) -> bool {
        let first = self.ast.first(d);
        let is = |d: DeclId| {
            let d = self.ast.first(d);
            let written = self.ast.first(WrittenRefs::subst_written_decl(&self.ast, d));
            names.contains(&d) || names.contains(&written) || out.contains(&d)
        };
        let template = |d: DeclId| self.ast.spec_info(d).is_some_and(|(_, i)| is(i.template));
        if is(first) || template(first) {
            return true;
        }
        self.kind_of(first) == DeclKind::ParmVar
            && self.ast.decls.get(first).ctx().is_some_and(|f| is(f) || template(f))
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
