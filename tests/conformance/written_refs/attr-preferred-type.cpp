// The type named in clang's `preferred_type` on a bit-field (spec/ast.md
// §18.8, WP-6602; [dcl.attr.grammar]/6 leaves the argument of a vendor
// attribute to the implementation): each name of the type-id is an entry
// with the bit-field's declaration around it, in `__attribute__` and
// `[[clang::...]]`, before and after the declarator, and at its spelling in a
// macro's argument. A dependent name is `(dependent)` with no
// per-specialization row, as no instantiation substitutes the argument; a
// specialization that the argument itself instantiates (`Via<kind>`) has its
// rows.
//@ written-refs: attr-preferred-type.refs
#include "Inputs/attr_preferred_type.h"
sys::holder h;
sys::Pattern<sys::Box<int>> p;
