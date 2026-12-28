// [basic.lookup.elab]/1, [dcl.type.elab]/2: the lookup of an elaborated-type-
// specifier's name ignores non-type names only. A typedef-name, a class
// template or an alias template found beside the class, in the qualifier's own
// namespace, in a nominated one or through two using-directives, makes the
// reference ill-formed; the class is not taken in silence.
// Valid twin: tag-beside-type-name-ok.cpp.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 68:12 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 67:47 note "declared here"
//@ diag: 70:13 error "template 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 69:62 note "declared here"
//@ diag: 72:13 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 62:27 note "declared here"
//@ diag: 76:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 75:59 note "declaration hides type"
//@ diag: 79:14 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 77:40 note "type declaration hidden"
//@ diag: 78:42 note "declaration hides type"
//@ diag: 82:15 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 80:52 note "declared here"
//@ diag: 86:12 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 62:27 note "declaration hides type"
//@ diag: 87:11 error "a type named 'U' is hidden by a declaration in a different namespace"
//@ diag: 61:42 note "type declaration hidden"
//@ diag: 62:42 note "declaration hides type"
//@ diag: 88:10 error "a type named 'E' is hidden by a declaration in a different namespace"
//@ diag: 61:53 note "type declaration hidden"
//@ diag: 62:57 note "declaration hides type"
//@ diag: 90:13 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 62:27 note "declaration hides type"
//@ diag: 92:13 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 63:41 note "declaration hides type"
//@ diag: 94:13 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 64:34 note "declaration hides type"
//@ diag: 100:8 error "reference to 'S' is ambiguous"
//@ diag: 61:22 note "candidate found by name lookup is 'a::S'"
//@ diag: 62:27 note "candidate found by name lookup is 't::S'"
//@ diag: 101:17 error "reference to 'U' is ambiguous"
//@ diag: 61:42 note "candidate found by name lookup is 'a::U'"
//@ diag: 62:42 note "candidate found by name lookup is 't::U'"
//@ diag: 106:10 error "reference to 'S' is ambiguous"
//@ diag: 61:22 note "candidate found by name lookup is 'a::S'"
//@ diag: 62:27 note "candidate found by name lookup is 't::S'"
//@ diag: 114:41 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 116:6 note "in instantiation of template class 'Q<N>' requested here"
//@ diag: 112:24 note "declared here"
//@ diag: 114:41 error "member 'S' found in multiple base classes of different types"
//@ diag: 117:6 note "in instantiation of template class 'Q<O>' requested here"
//@ diag: 111:19 note "member type 'M::S' found by ambiguous name lookup"
//@ diag: 112:24 note "member type 'int' found by ambiguous name lookup"
//@ diag: 118:44 error "a type named 'S' is hidden by a declaration in a different namespace"
//@ diag: 61:22 note "type declaration hidden"
//@ diag: 62:27 note "declaration hides type"
namespace a { struct S { int v; }; union U {}; enum E {}; }
namespace t { typedef int S; typedef int U; typedef int E; }
namespace u { template <class T> struct S {}; }
namespace w { template <class T> using S = T; }

// A direct member of the qualifier's namespace.
namespace h1 { using namespace a; typedef int S; }
struct h1::S *a1;
namespace h1b { using namespace a; template <class T> struct S {}; }
struct h1b::S *a2;
namespace h1c { using namespace a; using t::S; }
struct h1c::S *a3;

// Two nominated namespaces, one of them unnamed.
namespace h2 { using namespace a; namespace { typedef int S; } }
struct h2::S *b1;
namespace acme { namespace v1 { struct S { int v; }; } using namespace v1; }
namespace acme { namespace { typedef int S; } }
struct acme::S *b2;
namespace acme2 { inline namespace i { typedef int S; } }
namespace acme2 { namespace v1 { struct S { int v; }; } using namespace v1; }
struct acme2::S *b3;

// Two nominated namespaces.
namespace h3 { using namespace a; using namespace t; }
struct h3::S *c1;
union h3::U *c2;
enum h3::E *c3;
namespace h3r { using namespace t; using namespace a; }
struct h3r::S *c4;
namespace h3u { using namespace a; using namespace u; }
struct h3u::S *c5;
namespace h3w { using namespace a; using namespace w; }
struct h3w::S *c6;

// The unqualified name and the global one.
namespace h4 {
using namespace a;
using namespace t;
struct S *d1;
int f() { union U *p = nullptr; return !p; }
}
int g() {
  using namespace a;
  using namespace t;
  struct S *p = nullptr;
  return !p;
}

// At the instantiation of a template.
struct M { struct S {}; };
struct N { typedef int S; };
struct O : M, N {};
template <class T> struct Q { struct T::S *p; };
Q<M> e1;
Q<N> e2;
Q<O> e3;
template <class T> int q(T *) { struct h3::S *p = nullptr; return !p; }
