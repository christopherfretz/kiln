// [dcl.meaning.general]/3: a qualified definition conflicting with a
// using-declaration target is still diagnosed even when the target declaration
// itself was already marked invalid (e.g. redefinition or return-type clash)
// or deleted (WP-5515).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 22:42 error "redefinition of 'f'"
//@ diag: 22:20 note "previous definition is here"
//@ diag: 24:9 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 22:42 note "target of using declaration"
//@ diag: 23:24 note "using declaration"
//@ diag: 26:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 26:20 note "previous declaration is here"
//@ diag: 28:9 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 26:20 note "target of using declaration"
//@ diag: 27:26 note "using declaration"
//@ diag: 32:10 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 30:21 note "target of using declaration"
//@ diag: 31:26 note "using declaration"

namespace a { void f(int) = delete; void f(int) {} }
namespace o { using a::f; }
void o::f(int) {}

namespace a2 { int g(int); double g(int); }
namespace o2 { using a2::g; }
int o2::g(int) { return 0; }

namespace a3 { void h(int) = delete; }
namespace o3 { using a3::h; }
void o3::h(int) {}
