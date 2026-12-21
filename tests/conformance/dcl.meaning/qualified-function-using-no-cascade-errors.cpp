// [dcl.meaning.general]/3: a qualified definition conflicting with a
// using-declaration target is marked invalid so subsequent calls and
// address-of expressions do not cascade into ambiguity errors (WP-5515).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 13:8 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 11:19 note "target of using declaration"
//@ diag: 12:24 note "using declaration"

namespace a { int f(int); }
namespace o { using a::f; }
int o::f(int x) { return x; }
int use() { return o::f(1) + a::f(2); }
void take(int (*)(int));
void use2() { take(&o::f); }
