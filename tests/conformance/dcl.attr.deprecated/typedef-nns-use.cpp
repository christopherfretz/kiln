// [dcl.attr.deprecated]/4, [basic.lookup.qual.general]/1: a typedef-name or
// alias-declaration's name written as a nested-name-specifier component is a
// use of it; clang's BuildCXXNestedNameSpecifier diagnoses it at the `::`, and
// a later use as a type-name warns again.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 13:3 warning "'GT' is deprecated"
//@ diag: 12:12 note "'GT' has been explicitly marked deprecated here"
//@ diag: 14:1 warning "'GT' is deprecated"
//@ diag: 12:12 note "'GT' has been explicitly marked deprecated here"
template <class X> struct Box { using type = X; };
using GT [[deprecated]] = Box<int>;
GT::type x = 0;
GT y{};
