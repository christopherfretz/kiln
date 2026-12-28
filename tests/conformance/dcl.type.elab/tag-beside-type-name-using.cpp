// [namespace.udecl]/1, [dcl.type.elab]/2: a using-declaration whose lookup
// finds a class and, from another place, a typedef-name for it names the
// typedef-name. `struct S` after it is ill-formed in a block, also in a nested
// block, a member function, a lambda and a template, and as a friend.
// Well-formed twin: tag-beside-type-name-using-ok.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 48:31 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 49:33 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 50:29 error "type alias 'E' cannot be referenced with the 'enum' specifier"
//@ diag: 43:61 note "declared here"
//@ diag: 51:32 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 44:29 note "declared here"
//@ diag: 52:31 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 42:28 note "declared here"
//@ diag: 53:31 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 54:43 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 55:42 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 56:45 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 57:51 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 63:34 error "typedef 'tm' cannot be referenced with the 'struct' specifier"
//@ diag: 62:49 note "declared here"
//@ diag: 65:52 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 43:40 note "declared here"
//@ diag: 66:53 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 44:29 note "declared here"
//@ diag: 70:47 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 70:37 note "declared here"
//@ diag: 73:32 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 72:29 note "declared here"
//@ diag: 76:53 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 42:28 note "declared here"
namespace N { struct S {}; enum E { e0 }; union U {}; }
namespace M { typedef N::S S; }
namespace a { using N::S; typedef N::S S; using N::E; using E = N::E; }
namespace ar { typedef N::S S; using N::S; }
namespace b { using N::S; using M::S; }
namespace e { using a::S; }

int f1() { using a::S; struct S *p = 0; return !p; }
int f2() { using a::S; { struct S *p = 0; return !p; } }
int f3() { using a::E; enum E *p = 0; return !p; }
int f4() { using ar::S; struct S *p = 0; return !p; }
int f5() { using b::S; struct S *p = 0; return !p; }
int f7() { using e::S; struct S *p = 0; return !p; }
int f8() { using a::S; using a::S; struct S *p = 0; return !p; }
struct K1 { int f() { using a::S; struct S *p = 0; return !p; } };
int f9() { using a::S; auto l = [] { struct S *p = 0; return !p; }; return l(); }
template <class T> int g1(T) { using a::S; struct S *p = 0; return !p; }
template int g1(int);

// The C library's shape.
extern "C" { struct tm { int tm_sec; }; }
namespace lib { using ::tm; typedef struct ::tm tm; }
int t1() { using lib::tm; struct tm *p = 0; return !p; }

namespace d1 { using a::S; class K { friend struct S; int k; }; }
namespace d2 { using ar::S; class K { friend struct S; int k; }; }

// Two typedef-names in one block: the later one is found.
namespace o { struct S {}; typedef struct S S; }
int h1() { using o::S; typedef o::S S; struct S *p = 0; return !p; }
// Of two found by one using-declaration, the first.
namespace oa { typedef o::S S; using o::S; }
int h2() { using oa::S; struct S *p = 0; return !p; }
// The friend too.
namespace oc { using N::S; using M::S; typedef N::S S; }
namespace d3 { using oc::S; class K { friend struct S; int k; }; }
