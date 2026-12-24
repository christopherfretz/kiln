// [meta.unary.prop]: clang 22 has no reason to give for a class that is not
// trivially copyable because a `const` member of class type leaves its
// assignment operators without a function to call (WP-6272): the class is
// named and shown, nothing more. `D` holds `C` and is trivially copyable.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 16:15 error "static assertion failed due to requirement '__is_trivially_copyable(C)'"
//@ diag: 16:15 note "'C' is not trivially copyable"
//@ diag: 14:8 note "'C' defined here"
//@ diag: 17:15 error "static assertion failed due to requirement '!__is_trivially_copyable(D)'"
struct I { int i; };
//
struct C { const I i; };
struct D { C c; };
static_assert(__is_trivially_copyable(C));
static_assert(!__is_trivially_copyable(D));
