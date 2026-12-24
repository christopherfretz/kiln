// [basic.lookup.elab]/1, [dcl.type.elab]/2: a qualified friend class is a
// reference; a typedef-name found beside the class makes it ill-formed, also
// at the instantiation. `friend class-key T::S;` with a typedef `S` is
// ill-formed, `friend typename T::S;` is not.
// Valid twin: tag-beside-type-name-ok.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 33:49 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 30:46 note "declared here"
//@ diag: 33:69 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 28:22 note "type declaration hidden"
//@ diag: 31:58 note "declaration hides type"
//@ diag: 33:89 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 28:22 note "type declaration hidden"
//@ diag: 29:27 note "declaration hides type"
//@ diag: 36:28 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 28:22 note "type declaration hidden"
//@ diag: 29:27 note "declaration hides type"
//@ diag: 37:48 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 30:46 note "declared here"
//@ diag: 42:48 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 44:7 note "in instantiation of template class 'F4<N>' requested here"
//@ diag: 40:28 note "declared here"
//@ diag: 42:48 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 45:7 note "in instantiation of template class 'F4<O>' requested here"
//@ diag: 41:24 note "declared here"
namespace a { struct S { int v; }; }
namespace t { typedef int S; }
namespace b { using namespace a; typedef int S; }
namespace u { using namespace a; namespace { typedef int S; } }
namespace d { using namespace a; using namespace t; }
class F1 { friend struct a::S; friend struct b::S; friend struct u::S; friend struct d::S; };
using namespace a;
using namespace t;
class F2 { friend struct ::S; };
template <class T> class F3 { friend struct b::S; };
F3<int> f3;
struct M { struct S {}; };
struct N : M { typedef int S; };
struct O { typedef int S; };
template <class T> class F4 { friend struct T::S; friend typename T::S; };
F4<M> f4;
F4<N> f5;
F4<O> f6;
