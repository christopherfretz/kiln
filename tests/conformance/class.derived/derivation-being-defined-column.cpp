//@ skip(clang): clang reports this error at the argument's begin (16:25); the test pins kiln's column
// Kiln-only twin of derivation-being-defined.cpp (WP-5056), which checks
// only the line of this error because the columns differ. Inside its own
// member-specification D is reference-related to no base, so `const Meta &`
// cannot bind to `self()` ([dcl.init.ref]/4, clang
// `CompareReferenceRelationship`). Kiln reports the error at the call's `(`.
//@ expect: compile-fail
//@ std: c++11
//@ strict-diags
//@ diag: 16:29 error "no viable conversion from 'D' to 'const Meta'"
//@ diag: 15:30 note "passing argument to parameter here"
#include "Inputs/being-defined-bases.h"
struct D : Meta {
  static D &self();
  static char rt(const Meta &); static int rt(...);
  using T = decltype(rt(self()));
};
