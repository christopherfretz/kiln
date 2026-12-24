// [dcl.fct.default]/4: a default argument shall not be redefined in the
// same scope: a definition through the enclosing namespace adds to the
// default arguments of the inline namespace's declaration. Valid twin:
// redeclared-after-using-inline-namespace-run.cpp (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:24 error "redefinition of default argument"
//@ diag: 13:21 note "previous definition is here"
//@ diag: 21:28 error "redefinition of default argument"
//@ diag: 18:25 note "previous definition is here"
// clang-format off
namespace q { inline namespace v {
int direct(int, int = 5);
}
}
int q::direct(int, int b = 5) { return b; }
namespace q { inline namespace v {
int through_us(int, int = 5);
}
using v::through_us; }
int q::through_us(int, int b = 6) { return b; }
