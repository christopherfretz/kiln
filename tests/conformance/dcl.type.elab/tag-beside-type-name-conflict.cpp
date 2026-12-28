// [namespace.udecl]/13, [basic.lookup.elab]/1: a class that conflicts with a
// using-declaration for a typedef-name is diagnosed once; a later
// elaborated-type-specifier takes the class.
//@ std: c++17
//@ expect: compile-fail
//@ skip(clang): clang 19 and 22 add "reference to 'S' is ambiguous" for each use
//@ strict-diags
//@ diag: 12:27 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 11:27 note "target of using declaration"
//@ diag: 12:24 note "using declaration"
namespace y { typedef int S; }
namespace b { using y::S; struct S {}; struct S *p; }
struct b::S *q;
namespace c { using namespace b; }
struct c::S *r;
