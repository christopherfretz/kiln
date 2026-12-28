// [basic.lookup.elab]/1, [dcl.type.elab]/2: a typedef-name or type template
// of a nearer scope hides two classes that would be ambiguous. The reference
// is ill-formed for the nearer name, in every scope and form.
// Twin with one class: tag-hidden-by-type-name.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:8 error "reference to 'S' is ambiguous"
//@ diag: 35:22 note "candidate found by name lookup is 'a::S'"
//@ diag: 36:22 note "candidate found by name lookup is 'b::S'"
//@ diag: 40:38 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 40:28 note "declared here"
//@ diag: 41:38 error "type alias 'S' cannot be referenced with the 'class' specifier"
//@ diag: 41:22 note "declared here"
//@ diag: 42:62 error "template 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 42:42 note "declared here"
//@ diag: 43:54 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:29 note "declared here"
//@ diag: 44:68 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 44:28 note "declared here"
//@ diag: 45:68 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 45:28 note "declared here"
//@ diag: 46:34 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 46:24 note "declared here"
//@ diag: 47:50 error "type alias 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 47:25 note "declared here"
//@ diag: 48:45 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 48:25 note "declared here"
//@ diag: 49:35 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 49:25 note "declared here"
//@ diag: 50:52 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 50:42 note "declared here"
//@ diag: 52:10 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 51:13 note "declared here"
namespace a { struct S { int x; }; }
namespace b { struct S { int x; }; }
using namespace a;
using namespace b;
struct S *none;
namespace m1 { typedef int S; struct S *p; }
namespace m2 { using S = long; class S *p; }
namespace m3 { template <class T> struct S {}; void f(struct S *); }
namespace m4 { typedef a::S S; int k = sizeof(struct S *); }
namespace m5 { typedef int S; template <class T> struct X { struct S *p; }; }
namespace m6 { typedef int S; struct X { template <class T> struct S *f(T); }; }
int f1() { typedef int S; struct S *p = nullptr; return !p; }
int f2(void *v) { using S = int; return !(struct S *)v; }
auto f3() { typedef int S; return [](struct S *) {}; }
struct C1 { typedef int S; struct S *p; };
template <class T> struct C2 { typedef T S; struct S *p; };
typedef int S;
struct ::S *q;
