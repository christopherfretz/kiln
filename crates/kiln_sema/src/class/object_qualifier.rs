//! The first name of a member access's qualifier in the object's class
//! ([basic.lookup.qual.general]/2-3; spec/sema-templates.md "The first name
//! of a member access's qualifier", WP-5792).

use kiln_ast::decl::DeclKind;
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
