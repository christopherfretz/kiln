// [namespace.def.general]/7, [basic.lookup.general]/1, [basic.lookup.qual]/1:
// the members of an inline namespace are found by lookup in its parent, so
// a name declared both in a namespace and in an element of its inline
// namespace set (or in two sibling inline namespaces, or an inline
// namespace of an inline namespace) names two entities and a lookup that
// finds both is ambiguous: as a nested-name-specifier (`acme::`), a
// namespace-name of a namespace alias or using-directive, a class
// template's name in a qualified template-id, and a type or value, qualified
// or not. clang: "reference to 'x' is ambiguous" with a "candidate found by
// name lookup" note each. Reported by a tooling client (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 49:91 error "reference to 'acme' is ambiguous"
//@ diag: 49:11 note "candidate found by name lookup is 'acme'"
//@ diag: 49:64 note "candidate found by name lookup is 'outer::acme'"
//@ diag: 51:121 error "reference to 'm' is ambiguous"
//@ diag: 51:26 note "candidate found by name lookup is 'q1::m'"
//@ diag: 51:95 note "candidate found by name lookup is 'q1::o1::m'"
//@ diag: 52:121 error "reference to 'm' is ambiguous"
//@ diag: 52:48 note "candidate found by name lookup is 'q2::o1::m'"
//@ diag: 52:97 note "candidate found by name lookup is 'q2::o2::m'"
//@ diag: 54:22 error "reference to 'm' is ambiguous"
//@ diag: 53:25 note "candidate found by name lookup is 'W::m'"
//@ diag: 53:71 note "candidate found by name lookup is 'W::I::m'"
//@ diag: 56:18 error "reference to 'm' is ambiguous"
//@ diag: 53:25 note "candidate found by name lookup is 'W::m'"
//@ diag: 53:71 note "candidate found by name lookup is 'W::I::m'"
//@ diag: 57:20 error "reference to 'm' is ambiguous"
//@ diag: 53:25 note "candidate found by name lookup is 'W::m'"
//@ diag: 53:71 note "candidate found by name lookup is 'W::I::m'"
//@ diag: 59:22 error "reference to 'S' is ambiguous"
//@ diag: 58:22 note "candidate found by name lookup is 'V::S'"
//@ diag: 58:71 note "candidate found by name lookup is 'V::I::S'"
//@ diag: 61:5 error "reference to 'S' is ambiguous"
//@ diag: 60:42 note "candidate found by name lookup is 'V2::S'"
//@ diag: 60:95 note "candidate found by name lookup is 'V2::I::S'"
//@ diag: 63:23 error "reference to 'v' is ambiguous"
//@ diag: 62:20 note "candidate found by name lookup is 'V3::v'"
//@ diag: 62:69 note "candidate found by name lookup is 'V3::A::v'"
//@ diag: 65:5 error "reference to 'S' is ambiguous"
//@ diag: 64:44 note "candidate found by name lookup is 'V4::A::S'"
//@ diag: 64:80 note "candidate found by name lookup is 'V4::B::S'"
//@ diag: 66:65 error "reference to 'S' is ambiguous"
//@ diag: 66:23 note "candidate found by name lookup is 'V5::S'"
//@ diag: 66:57 note "candidate found by name lookup is 'V5::I::S'"
//@ diag: 67:59 error "reference to 'vg' is ambiguous"
//@ diag: 67:5 note "candidate found by name lookup is 'vg'"
//@ diag: 67:35 note "candidate found by name lookup is 'VI::vg'"
namespace acme { int g(); } inline namespace outer { namespace acme {} } int u() { return acme::g(); }

namespace q1 { namespace m { int g(); } inline namespace o1 { inline namespace o2 { namespace m {} } } int u() { return m::g(); } }
namespace q2 { inline namespace o1 { namespace m { int g(); } } inline namespace o2 { namespace m {} } int u() { return m::g(); } }
namespace W { namespace m { int g(); } inline namespace I { namespace m {} } }
int q3() { return W::m::g(); }
namespace T {}
namespace X = W::m;
using namespace W::m;
namespace V { struct S { static int x; }; inline namespace I { struct S { static int y; }; } }
int q4() { return V::S::x; }
namespace V2 { template <class T> struct S {}; inline namespace I { template <class T> struct S {}; } }
V2::S<int> q5;
namespace V3 { int v; inline namespace A { inline namespace B { int v; } } }
int q6() { return V3::v; }
namespace V4 { inline namespace A { struct S {}; } inline namespace B { struct S {}; } }
V4::S q7;
namespace V5 { struct S {}; inline namespace I { struct S {}; } S s; }
int vg; inline namespace VI { int vg; } int q8() { return vg; }

// Valid: a namespace reopened through the inline namespace set is one
// namespace; one entity found twice; overloads across the set; a
// nested-name-specifier ignores a variable of the name.
namespace std2 { inline namespace v1 { namespace ranges { int g(); } } namespace ranges { int h(); } }
int ok1() { return std2::ranges::g() + std2::ranges::h(); }
namespace ok2 { inline namespace I { extern int v; } using I::v; int u() { return v; } }
namespace ok3 { void f(int); inline namespace I { void f(double); } void u() { f(1); f(1.0); } }
namespace ok4 { namespace m { int g(); } inline namespace I { int m; } int u() { return m::g(); } }
namespace ok5 { namespace m { int g(); } namespace n = m; inline namespace I { namespace m2 = m; } int u() { return n::g() + m2::g(); } }
