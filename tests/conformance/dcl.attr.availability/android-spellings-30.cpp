// clang's `availability` as NDK-style headers spell it, each declaration
// used: a class marked `unavailable` (a variable, a local and
// `sizeof`), a namespace `strict, introduced=31`, `#pragma clang attribute`
// applying `unavailable` to a namespace, and a function with
// `introduced=21, obsoleted=29, replacement=` (obsoleted at API level 30;
// `replacement=` adds nothing to the message). As in clang 22 and 19.
// WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 29:1 error "'S' is unavailable: not available on Android"
//@ diag: 24:60 note "'S' has been explicitly marked unavailable here"
//@ diag: 30:11 error "'S' is unavailable: not available on Android"
//@ diag: 24:60 note "'S' has been explicitly marked unavailable here"
//@ diag: 30:23 error "'a3' is unavailable: obsoleted in Android 29"
//@ diag: 23:5 note "'a3' has been explicitly marked unavailable here"
//@ diag: 30:31 error "'n' is unavailable: introduced in Android 31 android"
//@ diag: 25:11 note "'n' has been explicitly marked unavailable here"
//@ diag: 30:40 error "'m' is unavailable: not available on Android"
//@ diag: 27:11 note "'m' has been explicitly marked unavailable here"
//@ diag: 30:60 error "'S' is unavailable: not available on Android"
//@ diag: 24:60 note "'S' has been explicitly marked unavailable here"
int a3() __attribute__((availability(android, introduced=21, obsoleted=29, replacement="b")));
struct __attribute__((availability(android, unavailable))) S {};
namespace n __attribute__((availability(android, strict, introduced=31))) { int f(); }
#pragma clang attribute push(__attribute__((availability(android, unavailable))), apply_to = namespace)
namespace m { int g(); }
#pragma clang attribute pop
S s;
int u() { S t; return a3() + n::f() + m::g() + (int)sizeof(S); }
