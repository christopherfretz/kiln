// [dcl.meaning.general]/2, [namespace.udecl]/11: a qualified variable or
// variable template definition in a namespace does not look through
// using-directives and cannot conflict with the target of a using-declaration
// in that namespace or its inline namespaces (WP-3825).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:27 error "no member named 'v' in namespace 'N1'"
//@ diag: 24:9 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 22:27 note "target of using declaration"
//@ diag: 23:26 note "using declaration"
//@ diag: 28:27 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 26:45 note "target of using declaration"
//@ diag: 27:26 note "using declaration"
//@ diag: 32:9 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 30:27 note "target of using declaration"
//@ diag: 31:47 note "using declaration"

namespace M1 { template<class T> extern int v; }
namespace N1 { using namespace M1; }
template<class T> int N1::v = 2;

namespace M2 { extern int x; }
namespace N2 { using M2::x; }
int N2::x = 1;

namespace M3 { template<class T> extern int v; }
namespace N3 { using M3::v; }
template<class T> int N3::v = 2;

namespace M4 { extern int y; }
namespace N4 { inline namespace I { using M4::y; } }
int N4::y = 1;

// Positive control: variable declared directly in an inline namespace.
namespace N5 { inline namespace I { extern int ok; } }
int N5::ok = 1;
