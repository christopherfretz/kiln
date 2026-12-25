//! The classes an implicit conversion reads (spec/ast.md §18.14.11, WP-6409).
//!
//! Forming a conversion to or from a class reads the class's constructors or
//! conversion functions. Only a conversion that is performed leaves a row
//! (its constructor or conversion function, §18.15). One that fails, or that
//! belongs to an overload that is not chosen, leaves none, and an edit of the
//! class can change the answer. The holder of the read therefore keeps the
//! class until it closes, and counts a miss for each class that nothing it
//! recorded names.

use kiln_ast::decl::{DeclKind, PayloadClass};
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{ExtentChargeEvent, SubstKind, WrittenRefs};
use kiln_ast::{ArgListId, DeclId, QualType};
use kiln_source::fx::FxHashSet;

use super::{Extent, ExtentHolder, KeyScope, KeyScopeId, ScopeEvent};
use crate::Sema;
use crate::init::InitList;

impl Sema<'_, '_> {
    /// Notes that a user-defined conversion to or from `q` was looked for:
    /// its class, behind references, is read.
    pub(crate) fn note_conversion_read(&mut self, q: QualType) {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || !self.key_edges_open()
        {
            return;
        }
        let q = self.non_reference(q);
        if let Some(class) = self.ast.types.as_record(q) {
            self.note_conversion_class(self.ast.first(class));
        }
    }

    /// The initializer-list constructors of `class` are looked at for `l`. An
    /// empty list converts nothing.
    pub(crate) fn note_list_ctor_read(&mut self, l: &InitList, class: DeclId) {
        if !l.items.is_empty() {
            self.note_conversion_read(self.class_type(class));
        }
    }

    /// A conversion function to `to` gives a `result`. When both are classes,
    /// it is looked at whether the result's class is derived from the target.
    pub(crate) fn note_conversion_result_read(&mut self, result: QualType, to: QualType) {
        let target = self.non_reference(to);
        if self.ast.types.as_record(target).is_some() {
            self.note_conversion_read(result);
        }
    }

    /// Hands the reads `classes` of a deduction that succeeded, and so
    /// commits no key, to the holder that ran it.
    pub(super) fn hand_off_conversion_reads(&mut self, classes: Vec<DeclId>) {
        for class in classes {
            self.note_conversion_class(class);
        }
    }

    fn note_conversion_class(&mut self, class: DeclId) {
        let scope = self.written_key_scope();
        // The specialization a deduction forms keeps its own account: a
        // deduction that succeeds commits no key.
        let deduction = scope
            .is_some_and(|id| self.key_scopes.scopes[id.0 as usize].kind == SubstKind::Deduction);
        if let Some(id) = scope
            && !deduction
        {
            self.push_conversion_read(id, class, false);
            return;
        }
        if scope.is_none() && self.written_key_owner().is_some() {
            // A repeat: the key has the account of its first run.
            return;
        }
        let holder = self.extent_holder();
        let in_extent =
            holder == ExtentHolder::Extent && !self.is_no_value_suppressed(ExtentHolder::Extent);
        if let Some(id) = scope {
            self.push_conversion_read(id, class, in_extent);
        }
        if in_extent {
            if let Some(e) = self.key_scopes.extents.last_mut()
                && !e.missed
                && !e.conversions.contains(&class)
            {
                e.conversions.push(class);
            }
        } else if scope.is_some() {
            return;
        } else if let ExtentHolder::Key(id) = holder {
            self.push_conversion_read(id, class, false);
        } else {
            if holder == ExtentHolder::Attempt {
                self.note_extent_miss(None, ExtentChargeEvent::UnnamedConversion);
            }
            return;
        }
        // A memoized answer computed under this holder does not repeat the
        // read for the next one, which may not name the class.
        let target = self.charge_target_for(holder);
        self.taint_memo_frames(target, None);
    }

    fn push_conversion_read(&mut self, id: KeyScopeId, class: DeclId, in_extent: bool) {
        let events = &mut self.key_scopes.scopes[id.0 as usize].events;
        let read = ScopeEvent::Conversion(class, in_extent);
        if events.last() != Some(&read) {
            events.push(read);
        }
    }

    /// Counts one miss of `s`, closing as the key of `args`, for each class a
    /// conversion read that no row of it and nothing in its header names.
    pub(super) fn count_conversion_reads(&self, s: &mut KeyScope, args: ArgListId) {
        let n = self.unnamed_conversion_reads(s, args, false).len();
        s.misses = s.misses.saturating_add(u16::try_from(n).unwrap_or(u16::MAX));
    }

    /// The classes conversions of `s`, closing as the key of `args`, read
    /// that no row of it and nothing in its header names; with `handed`, only
    /// those that no extent has.
    pub(super) fn unnamed_conversion_reads(
        &self,
        s: &KeyScope,
        args: ArgListId,
        handed: bool,
    ) -> Vec<DeclId> {
        let mut reads: Vec<DeclId> = Vec::new();
        for &e in &s.events {
            if let ScopeEvent::Conversion(c, in_extent) = e
                && !(handed && in_extent)
                && !reads.contains(&c)
            {
                reads.push(c);
            }
        }
        if reads.is_empty() {
            return reads;
        }
        let mut named = self.classes_named_by_key(s, args);
        reads.retain(|c| !named.contains(c));
        if !reads.is_empty() {
            self.name_definition_closure(&mut named);
            reads.retain(|c| !named.contains(c));
        }
        reads
    }

    /// What `s`, closing as the key of `args`, names itself: its header, the
    /// scopes around it and its rows. The definitions of these classes name
    /// more ([`Self::name_definition_closure`]).
    pub(super) fn classes_named_by_key(&self, s: &KeyScope, args: ArgListId) -> FxHashSet<DeclId> {
        let refs = &self.ast.written_refs;
        let mut named = WrittenRefs::header_decls(&self.ast, s.template, Some(args));
        for r in &s.rows {
            self.name_with_scopes([r.entity, r.found, r.naming_class], &mut named);
        }
        for &e in &s.events {
            match e {
                ScopeEvent::Twin(id, _) => {
                    let r = refs.spec(id);
                    self.name_with_scopes([r.entity, r.found, r.naming_class], &mut named);
                }
                ScopeEvent::TokenLessTwin(id, _) => {
                    let r = refs.token_less(id);
                    self.name_with_scopes([r.entity, r.found, None], &mut named);
                }
                _ => {}
            }
        }
        named
    }

    /// Whether extent `e`, which ends, read a class in a conversion that
    /// neither its entity nor a row of it names.
    pub(super) fn extent_conversion_missed(&self, e: &Extent) -> bool {
        if e.conversions.is_empty() {
            return false;
        }
        let refs = &self.ast.written_refs;
        let mut named = WrittenRefs::header_decls(&self.ast, e.entity, None);
        for i in e.spec_mark..refs.spec_len_raw() {
            if let Some((_, r)) = refs.spec_id_at(i)
                && self.ast.first(r.spec) == e.entity
            {
                self.name_with_scopes([r.entity, r.found, r.naming_class], &mut named);
            }
        }
        for i in e.tl_mark..refs.token_less_len_raw() {
            if let Some((_, r)) = refs.token_less_id_at(i)
                && r.spec.or(r.holder).is_some_and(|d| self.ast.first(d) == e.entity)
            {
                self.name_with_scopes([r.entity, r.found, None], &mut named);
            }
        }
        if e.conversions.iter().all(|c| named.contains(c)) {
            return false;
        }
        self.name_definition_closure(&mut named);
        e.conversions.iter().any(|c| !named.contains(c))
    }

    /// Adds the closure of the definitions of the classes in `named`: their
    /// bases and the types of their non-static data members, through arrays,
    /// and so on through those (spec/ast.md §18.14.11). A pointer, reference
    /// or pointer-to-member member reads no definition. The definition of an
    /// instantiated class is not followed: a record names it by its name
    /// only. Bounded; a class past the bound stays unnamed.
    pub(super) fn name_definition_closure(&self, named: &mut FxHashSet<DeclId>) {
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
            if steps > 1024 {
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
