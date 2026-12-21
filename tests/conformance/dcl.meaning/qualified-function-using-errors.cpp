// [dcl.meaning.general]/3, [basic.scope.scope]/7: a qualified function or
// function-template declaration or definition cannot match a target brought
// into the qualifier namespace only by a using-declaration (WP-4597).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 62:8 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 56:75 note "target of using declaration"
//@ diag: 58:41 note "using declaration"
//@ diag: 63:19 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 56:75 note "target of using declaration"
//@ diag: 58:41 note "using declaration"
//@ diag: 67:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 65:24 note "target of using declaration"
//@ diag: 66:33 note "using declaration"
//@ diag: 68:12 error "out-of-line definition of 'f' does not match any declaration in namespace 'old2'"
//@ diag: 69:30 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 65:69 note "target of using declaration"
//@ diag: 66:51 note "using declaration"
//@ diag: 70:30 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 65:98 note "target of using declaration"
//@ diag: 66:69 note "using declaration"
//@ diag: 71:23 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 65:125 note "target of using declaration"
//@ diag: 66:88 note "using declaration"
//@ diag: 75:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:24 note "target of using declaration"
//@ diag: 74:33 note "using declaration"
//@ diag: 76:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:37 note "target of using declaration"
//@ diag: 74:51 note "using declaration"
//@ diag: 77:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:51 note "target of using declaration"
//@ diag: 74:70 note "using declaration"
//@ diag: 78:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:85 note "target of using declaration"
//@ diag: 74:89 note "using declaration"
//@ diag: 79:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 73:109 note "target of using declaration"
//@ diag: 74:115 note "using declaration"
//@ diag: 79:34 error "use of undeclared identifier 'unknown_var'"
//@ diag: 84:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 81:23 note "target of using declaration"
//@ diag: 83:30 note "using declaration"
//@ diag: 89:19 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 86:28 note "target of using declaration"
//@ diag: 87:62 note "using declaration"
//@ diag: 93:15 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 91:29 note "target of using declaration"
//@ diag: 92:39 note "using declaration"
//@ diag: 97:12 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 95:17 note "target of using declaration"
//@ diag: 96:26 note "using declaration"
//@ diag: 100:35 error "deduction guide must be declared in the same scope as template 'acme::DG'"
//@ diag: 99:43 note "template is declared here"

namespace acme { struct A {}; struct B {}; struct C {}; namespace sub { B f(C &); } }
namespace old { using ::acme::A; using ::acme::C; using ::acme::B; }
namespace old::sub { using ::acme::sub::f; }

// Reached via using-directive + using-declaration, and directly qualified.
using namespace old;
B sub::f(C &c) { A a; return B(); }
acme::B old::sub::f(acme::C &c) { return acme::B(); }

namespace acme2 { void f(int); void f(long); template<class T> void h(T); template<class T> void hp(T *); struct C {}; void k(C &); }
namespace old2 { using ::acme2::f; using ::acme2::h; using ::acme2::hp; using ::acme2::k; void f(char); }
void old2::f(int) {}
void old2::f(double) {}
template<class T> void old2::h(T) {}
template<class T> void old2::hp(T *) {}
namespace old2 { void k(acme2::C &) {} }

namespace acme3 { void r(int); void da(int); void ne() noexcept; struct Op {}; void operator+(Op, Op); void body_once(); }
namespace old3 { using ::acme3::r; using ::acme3::da; using ::acme3::ne; using ::acme3::operator+; using ::acme3::body_once; }
void old3::r(int);
void old3::da(int = 0);
void old3::ne() {}
void old3::operator+(acme3::Op, acme3::Op) {}
void old3::body_once() { int x = unknown_var; }

namespace HopA { void hop(int); }
namespace HopB { using HopA::hop; }
namespace HopC { using HopB::hop; }
void HopC::hop(int) {}

namespace InlineSrc { void nested(); }
namespace InlineHost { inline namespace I { using InlineSrc::nested; } }
namespace InlineAlias = InlineHost;
void InlineAlias::nested() {}

namespace OrderedSrc { void external(); }
namespace Ordered { using OrderedSrc::external; inline namespace I { void external(); } }
void Ordered::external() {}

extern "C" void ext_c_fn(int);
namespace ExtC { using ::ext_c_fn; }
void ExtC::ext_c_fn(int) {}

namespace acme { template<class T> struct DG { DG(T); }; }
namespace old { using ::acme::DG; DG(int) -> DG<long>; }
