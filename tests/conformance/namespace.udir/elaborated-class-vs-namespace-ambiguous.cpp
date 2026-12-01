// [basic.lookup.general]/1, [basic.lookup.qual]/1, [namespace.udir]/2,
// [dcl.type.elab]: a class first declared by an elaborated-type-specifier
// in a parameter-declaration-clause (or a simple-declaration) belongs to the
// innermost enclosing namespace, so a using-directive nominating that
// namespace makes a nested-name-specifier `acme::` find both the class and a
// namespace `::acme`: the reference is ambiguous. clang: "reference to 'acme'
// is ambiguous" with a "candidate found by name lookup" note each. A
// qualified name finds one of them. Reported by a tooling client (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:15 error "reference to 'acme' is ambiguous"
//@ diag: 25:11 note "candidate found by name lookup is 'acme'"
//@ diag: 23:49 note "candidate found by name lookup is 'other::acme'"
//@ diag: 30:10 error "reference to 'a1' is ambiguous"
//@ diag: 29:11 note "candidate found by name lookup is 'a1'"
//@ diag: 27:30 note "candidate found by name lookup is 'o1::a1'"
//@ diag: 34:10 error "reference to 'a2' is ambiguous"
//@ diag: 33:11 note "candidate found by name lookup is 'a2'"
//@ diag: 31:37 note "candidate found by name lookup is 'o2::a2'"
//@ diag: 38:19 error "reference to 'a4' is ambiguous"
//@ diag: 37:11 note "candidate found by name lookup is 'a4'"
//@ diag: 35:44 note "candidate found by name lookup is 'o4::a4'"
namespace other { void f(struct acme *); struct acme { static constexpr int g() { return 1; } }; }
using namespace other;
namespace acme { constexpr int g() { return 2; } }
static_assert(acme::g() == 1);
namespace o1 { void f(struct a1 *); }
using namespace o1;
namespace a1 { constexpr int g() { return 2; } }
int x1 = a1::g();
namespace o2 { struct a2 *p; struct a2 { static int g(); }; }
using namespace o2;
namespace a2 { int g(); }
int x2 = a2::g();
namespace o4 { void f(struct a4 *); struct a4 { static int g(); }; }
using namespace o4;
namespace a4 { int g(); }
int u4() { return a4::g(); }
namespace o5 { void f(struct a5 *); struct a5 { static int g(); }; }
namespace a5 { int g(); }
int x5 = o5::a5::g() + ::a5::g();
