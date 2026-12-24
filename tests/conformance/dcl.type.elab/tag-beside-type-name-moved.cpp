// [basic.lookup.elab]/1, [dcl.type.elab]/2: a typedef-name in an unnamed
// namespace, or of a second nominated one, beside the class. Accepting one of
// these names picks an overload in silence: GCC 13 to 16.1 take the typedef
// (`which` is 2), kiln took the class. As written before the move, with
// `struct a::S` or `struct legacy::S`: tag-beside-type-name-moved-run.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:22 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 27:22 note "type declaration hidden"
//@ diag: 31:58 note "declaration hides type"
//@ diag: 37:21 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 27:22 note "type declaration hidden"
//@ diag: 34:27 note "declaration hides type"
//@ diag: 38:19 error "reference to 'S' is ambiguous"
//@ diag: 27:22 note "candidate found by name lookup is 'a::S'"
//@ diag: 34:27 note "candidate found by name lookup is 'c::S'"
//@ diag: 41:22 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 27:22 note "type declaration hidden"
//@ diag: 34:27 note "declaration hides type"
//@ diag: 45:22 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 27:22 note "type declaration hidden"
//@ diag: 43:41 note "declaration hides type"
//@ diag: 50:27 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 47:40 note "type declaration hidden"
//@ diag: 48:42 note "declaration hides type"
namespace a { struct S { int v; }; }
int which(a::S *) { return 1; }
int which(void *) { return 2; }

namespace b { using namespace a; namespace { typedef int S; } }
int f1() { struct b::S *p = nullptr; return which(p); }

namespace c { typedef int S; }
using namespace a;
using namespace c;
int f2() { struct ::S *p = nullptr; return which(p); }
int f3() { struct S *p = nullptr; return which(p); }

namespace n { using namespace a; using namespace c; }
int f4() { struct n::S *p = nullptr; return which(p); }

namespace d { template <class T> struct S {}; }
namespace m { using namespace a; using namespace d; }
int f5() { struct m::S *p = nullptr; return which(p); }

namespace acme { namespace v1 { struct S { int v; }; } using namespace v1; }
namespace acme { namespace { typedef int S; } }
int which(acme::v1::S *) { return 1; }
int main() { struct acme::S *p = nullptr; return which(p); }
