// -Wenum-alignment-changed: uses of an opaque enumeration's alignment by
// `alignof` of an `_Atomic` type, and by `sizeof` and `alignof` of a class
// that holds the enumeration as a member or in a base class.
//@ std: c++20
//@ skip(clang): kiln's own warning
//@ strict-diags
//@ diag: 23:34 warning "definition of 'Atomic' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 16:6 note "previous declaration is here"
//@ diag: 24:34 warning "definition of 'Member' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 18:6 note "previous declaration is here"
//@ diag: 25:34 warning "definition of 'OfBase' changes its alignment from 1 to 8 after that alignment, or the layout of a class with a member of the type, was used"
//@ diag: 20:6 note "previous declaration is here"

// (Each use below is unevaluated or in a function: no constant expression asks
// for the layout besides.)
enum Atomic : char;
int function() { return alignof(_Atomic(Atomic)); }
enum Member : char;
struct Holds { char c; Member e; }; using Size = decltype(sizeof(Holds));
enum OfBase : char;
struct Base { OfBase e; }; struct Derived : Base { int x; }; using Align = decltype(alignof(Derived));

enum __attribute__((aligned(8))) Atomic : char { A };
enum __attribute__((aligned(8))) Member : char { B };
enum __attribute__((aligned(8))) OfBase : char { C };
