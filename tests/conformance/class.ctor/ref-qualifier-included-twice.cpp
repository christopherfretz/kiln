// [class.mem.general]/23: a constructor or destructor has no
// ref-qualifier. A file entered twice (here this file, into two
// namespaces) reports the error once per entry, as clang 19 does: each
// entry is its own location range, and the ref-qualifier's location is
// in the entry the declaration is in (WP-3866).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:16 error "ref-qualifier '&' is not allowed on a constructor"
//@ diag: 21:16 error "ref-qualifier '&' is not allowed on a constructor"
//@ diag: 21:24 error "ref-qualifier '&&' is not allowed on a destructor"
//@ diag: 21:24 error "ref-qualifier '&&' is not allowed on a destructor"
#ifndef ENTERED
#define ENTERED
namespace first {
#include "ref-qualifier-included-twice.cpp"
}
namespace second {
#include "ref-qualifier-included-twice.cpp"
}
#else
struct S { S() &; ~S() &&; };
#endif
