// [namespace.udecl]/10 (WP-5267): an overload set returning through a
// using-shadow still conflicts if it includes a genuinely distinct
// function with the same signature as a declaration in the destination.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:16 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 9:27 note "target of using declaration"
//@ diag: 12:6 note "conflicting declaration"
namespace original { void f(int); }

namespace destination {
void f(int);
void f(double);
}

namespace through {
using destination::f;
using original::f;
}

namespace destination {
using through::f;
}
