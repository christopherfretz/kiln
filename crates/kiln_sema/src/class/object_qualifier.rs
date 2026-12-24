//! The first name of a member access's qualifier in the object's class
//! ([basic.lookup.qual.general]/2-3; spec/sema-templates.md "The first name
//! of a member access's qualifier", WP-5792).

use kiln_ast::decl::DeclKind;
use kiln_ast::ids::NnsId;
use kiln_ast::types::{Nns, TypeView};
use kiln_ast::{DeclId, QualType};
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::lookup::{Found, LookupKind};

/// What the lookup of the first name `N` of `x.N::...::m` in the class of
/// the object `x` finds ([`Sema::lookup_object_class_qualifier`]).
#[derive(Clone, Debug)]
pub(crate) enum ObjectClassQualifier {
    /// The class and its bases declare no `N` that is a type, a template or
    /// a namespace: the definition context's `N` stands.
    NotFound,
    /// `N` is this declaration of the class or a base.
    Found {
        /// The class, enumeration or template `N` names, through typedefs
        /// and using-declarations.
        entity: DeclId,
        /// The lookup's result: the declaration found, and the class it was
        /// looked up in.
        found: Found,
    },
    /// `N` is found in two base classes as different entities
    /// ([class.member.lookup]/6).
    Ambiguous(Found),
    /// Not decided here: the object's type is dependent or no class, or its
    /// class is incomplete or still has a dependent base.
    NotKnown,
}

impl Sema<'_, '_> {
    /// Looks up `name`, the first name of a member access's qualifier, in
    /// the class of an object of type `obj` (the pointee for `->`)
    /// ([basic.lookup.qual.general]/2). A pure query: it completes and
    /// instantiates nothing and diagnoses nothing. The member access itself
    /// completes the object's class ([expr.ref]/4), so a caller that acts on
    /// the answer asks after that; before it an incomplete class answers
    /// [`ObjectClassQualifier::NotKnown`].
    pub(crate) fn lookup_object_class_qualifier(
        &self,
        obj: QualType,
        name: Symbol,
    ) -> ObjectClassQualifier {
        if self.ast.types.is_dependent(obj) {
            return ObjectClassQualifier::NotKnown;
        }
        let Some(rec) = self.ast.types.as_record(obj) else {
            return ObjectClassQualifier::NotKnown;
        };
        let Some(def) = self.ast.definition(rec) else {
            return ObjectClassQualifier::NotKnown;
        };
        if self.has_dependent_bases_fail_closed(def, 0) {
            return ObjectClassQualifier::NotKnown;
        }
        self.lookup_qualifier_in_class(def, name)
    }

    /// [`Sema::lookup_object_class_qualifier`] for the object of a member
    /// access that is being substituted, whose class `c` may be one of a
    /// template that is still to be instantiated (a local class in a
    /// generic lambda, `struct L : T`, once `T` is known): unless another
    /// instantiation can change the answer ([`Sema::is_open_object_class`]),
    /// it is the class's.
    pub(crate) fn lookup_substituted_object_qualifier(
        &self,
        obj: QualType,
        name: Symbol,
    ) -> ObjectClassQualifier {
        match self.lookup_object_class_qualifier(obj, name) {
            ObjectClassQualifier::NotKnown => {}
            known => return known,
        }
        let Some(c) = self.plain_object_class(obj, false) else {
            return ObjectClassQualifier::NotKnown;
        };
        match self.ast.definition(c) {
            Some(def) if !self.is_open_object_class(c, None) => {
                self.lookup_qualifier_in_class(def, name)
            }
            _ => ObjectClassQualifier::NotKnown,
        }
    }

    /// `name` before `::` in the class defined by `def`, whose bases are
    /// all known.
    fn lookup_qualifier_in_class(&self, def: DeclId, name: Symbol) -> ObjectClassQualifier {
        let found = self.lookup_in_class(def, name, LookupKind::Nested);
        if found.ambiguity.is_some() || self.is_ambiguous_nested_lookup(&found) {
            return ObjectClassQualifier::Ambiguous(found);
        }
        match found.decls.first() {
            Some(&d) => {
                ObjectClassQualifier::Found { entity: self.qualifier_name_entity(d), found }
            }
            // A member declared later may still be named `name`.
            None if self.is_being_defined(def) => ObjectClassQualifier::NotKnown,
            None => ObjectClassQualifier::NotFound,
        }
    }

    /// Whether the first name of the qualifier of `x.N::m` (`arrow`:
    /// `x->N::m`), with `x` of type `bt`, is looked up again in the object's
    /// class at instantiation although that class is known: `x` is of a
    /// member or local class of a template in which the instantiation can
    /// find another `N` ([`Sema::is_open_object_class`]). `qual` is the
    /// qualifier as the definition resolved it. An object of a type that
    /// names no class yet (`T`) is not this query's.
    pub(crate) fn object_class_qualifier_open(
        &self,
        bt: QualType,
        arrow: bool,
        qual: NnsId,
    ) -> bool {
        let Some(c) = self.plain_object_class(bt, arrow) else { return false };
        let root = self.nns_root(qual);
        // `::N::m`, `TB<int>::m`, `decltype(e)::m`: no name that the class is
        // searched for again.
        self.nns_component_decl(root).is_some_and(|n| self.is_open_object_class(c, Some(n)))
    }

    /// Whether the first name `N` of the qualifier `qual` of the member
    /// access `x.N::m` (`arrow`: `x->N::m`) written here, with `x` of type
    /// `bt`, is bound now: the object's class is known (a member of the
    /// current instantiation, or no dependent type) and no specialization
    /// can find another `N` in it ([`Sema::is_open_object_class`]). An
    /// instantiation then keeps what the definition found, in the class or
    /// here ([`kiln_ast::expr::ExprFlags::QUALIFIER_BOUND`]). Asked at the
    /// definition, where `self.ctx` is the context the access is written in.
    pub(crate) fn object_class_qualifier_bound(
        &self,
        bt: QualType,
        arrow: bool,
        qual: NnsId,
    ) -> bool {
        let t = &self.ast.types;
        let Some(obj) = self.member_access_object(bt, arrow) else { return !t.is_dependent(bt) };
        let Some(c) = self.current_instantiation_record(obj) else {
            return !t.is_dependent(obj);
        };
        let root = self.nns_root(qual);
        // `x.N::m` with `N` found nowhere: a member of an unknown
        // specialization ([temp.dep.type]/6).
        if matches!(t.nns_view(root), Nns::Identifier { .. }) {
            return false;
        }
        !self.nns_component_decl(root).is_some_and(|n| self.is_open_object_class(c, Some(n)))
    }

    /// The type of the object of `x.m` (`arrow`: `x->m`) with `x` of type
    /// `bt`, sugar kept (the injected-class-name of a partial specialization
    /// is known only by it). `None` for `->` on anything but a pointer or an
    /// array.
    pub(crate) fn member_access_object(&self, bt: QualType, arrow: bool) -> Option<QualType> {
        if !arrow {
            Some(bt)
        } else if self.ast.types.is_pointer(bt) {
            self.pointee_sugared(bt)
        } else {
            self.ast.types.element(bt).filter(|_| self.ast.types.is_array(bt))
        }
    }

    /// The first component of `qual`.
    fn nns_root(&self, qual: NnsId) -> NnsId {
        let mut root = qual;
        while let Some(p) = self.ast.types.nns_prefix(root) {
            root = p;
        }
        root
    }

    /// The class an object of type `bt` (its pointee for `arrow`) has, when
    /// its type is a class that is neither a template's pattern nor a
    /// specialization.
    pub(crate) fn plain_object_class(&self, bt: QualType, arrow: bool) -> Option<DeclId> {
        let t = &self.ast.types;
        let obj = if !arrow {
            bt
        } else if t.is_pointer(bt) {
            t.pointee(bt)?
        } else {
            t.element(bt).filter(|_| t.is_array(bt))?
        };
        match t.view(t.canonical(obj).ty()) {
            TypeView::Record(c) => Some(c),
            _ => None,
        }
    }

    /// Whether a specialization can find another entity than the definition
    /// does for a name looked up in class `c`, the class of a member
    /// access's object ([temp.dep.type]): `c` is declared in a template, is
    /// not the current instantiation here (`self.ctx` is not in it), and
    ///
    /// - is incomplete, or
    /// - is (or is nested in) a named member class of a class template, which
    ///   can be explicitly specialized ([temp.dep.type]/10.3,
    ///   [temp.expl.spec]/1), or
    /// - has a base, at any depth, that is dependent or itself such a class.
    ///
    /// A complete local class without such a base has the same members in
    /// every instantiation: the definition's lookup is final. `name`, if
    /// known, is what the definition found: a member that a local class
    /// declares itself hides the bases' ([class.member.lookup]/4).
    pub(crate) fn is_open_object_class(&self, c: DeclId, name: Option<DeclId>) -> bool {
        self.open_object_class(c, name, 0)
    }

    fn open_object_class(&self, c: DeclId, name: Option<DeclId>, depth: u32) -> bool {
        if depth > 64 {
            return true;
        }
        let templated =
            |d: DeclId| self.ast.decls.get(d).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX);
        let def = self.ast.definition(c);
        if !templated(self.ast.first(c)) && !def.is_some_and(templated) {
            return false;
        }
        // The pattern of a class template or partial specialization is named
        // as a class only as the current instantiation, also in the body of
        // a friend, whose context is the namespace.
        if self.is_template_pattern_class(c) || self.encloses(c, self.ctx) {
            // The object itself: the definition's answer stands. As a base
            // class, its own bases decide.
            return depth > 0 && def.is_none_or(|d| self.has_open_base(d, depth));
        }
        let Some(def) = def else { return true };
        if self.is_specializable_member_class(def) {
            return true;
        }
        if let Some(n) = name
            && self.ast.decls.get(n).ctx().is_some_and(|x| self.ast.first(x) == self.ast.first(c))
        {
            return false;
        }
        self.has_open_base(def, depth)
    }

    /// Whether `c` is the pattern of a class template or of a class template
    /// partial specialization.
    pub(crate) fn is_template_pattern_class(&self, c: DeclId) -> bool {
        [Some(self.ast.first(c)), self.ast.definition(c)].into_iter().flatten().any(|d| {
            self.ast.described_template(d).is_some() || self.ast.partial_spec_info(d).is_some()
        })
    }

    fn has_open_base(&self, def: DeclId, depth: u32) -> bool {
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            // A class template's pattern named here (`struct L : C` in `C`).
            match self.current_instantiation_record(b.ty) {
                Some(r) => self.open_object_class(r, None, depth + 1),
                None => self.is_dependent_type(b.ty),
            }
        })
    }

    /// Whether `c`, or a class it is nested in that does not enclose
    /// `self.ctx`, is a named member class of a class template (not of a
    /// local class): an explicit specialization can replace it.
    fn is_specializable_member_class(&self, c: DeclId) -> bool {
        if self.is_local_class(c) {
            return false;
        }
        let mut cur = c;
        for _ in 0..1024 {
            let Some(outer) = self.ast.decls.get(cur).ctx() else { return false };
            if self.kind_of(outer) != DeclKind::CXXRecord {
                return false;
            }
            if !self.ast.decls.get(cur).name().is_empty() {
                return true;
            }
            cur = outer;
            if self.encloses(cur, self.ctx) {
                return false;
            }
        }
        true
    }

    /// The entity declaration `d`, found for a name before `::`, names.
    fn qualifier_name_entity(&self, d: DeclId) -> DeclId {
        match self.kind_of(d) {
            DeclKind::Namespace => self.ast.first(d),
            DeclKind::NamespaceAlias => self.ast.resolve_alias(d),
            DeclKind::CXXRecord | DeclKind::Enum => self.ast.definition(d).unwrap_or(d),
            _ => self.type_name_qualifier(d),
        }
    }
}
