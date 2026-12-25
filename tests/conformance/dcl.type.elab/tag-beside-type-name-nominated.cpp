// [namespace.qual]/2, [dcl.type.elab]/2: what each nominated namespace gives
// to a qualified elaborated-type-specifier is one result, without the names
// that were diagnosed as redefining a tag. Two classes in one namespace and a
// third in another are "hidden", as is a class beside a typedef-name.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:47 error "redefinition of 'S' as different kind of symbol"
//@ diag: 26:25 note "previous definition is here"
//@ diag: 31:48 error "redefinition of 'S' as different kind of symbol"
//@ diag: 31:23 note "previous definition is here"
//@ diag: 34:11 error "reference to 'S' is ambiguous"
//@ diag: 32:23 note "candidate found by name lookup is 'b2::S'"
//@ diag: 31:23 note "candidate found by name lookup is 'b1::S'"
//@ diag: 39:11 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 37:23 note "type declaration hidden"
//@ diag: 36:23 note "type declaration hidden"
//@ diag: 36:57 note "type declaration hidden"
//@ diag: 41:54 error "typedef redefinition with different types ('int' vs 'T')"
//@ diag: 41:39 note "previous definition is here"
//@ diag: 44:11 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 42:23 note "type declaration hidden"
//@ diag: 41:39 note "declaration hides type"
// One class; the alias template that redefines it is diagnosed once.
namespace z { struct S {}; }
namespace a1 { using z::S; template <class T> using S = T; }
namespace a2 { using z::S; }
namespace a { using namespace a1; using namespace a2; }
struct a::S *ap;
// Another class in the second namespace.
namespace b1 { struct S {}; template <class T> using S = T; }
namespace b2 { struct S {}; }
namespace b { using namespace b1; using namespace b2; }
struct b::S *bp;
// Two classes in the first namespace.
namespace c1 { struct S {}; inline namespace i { struct S {}; } }
namespace c2 { struct S {}; }
namespace c { using namespace c1; using namespace c2; }
struct c::S *cp;
// The invalid typedef is not in the notes.
namespace d1 { struct T {}; typedef T S; typedef int S; }
namespace d2 { struct S {}; }
namespace d { using namespace d1; using namespace d2; }
struct d::S *dp;
