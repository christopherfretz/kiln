// android-spellings-30.cpp at API level 21: the function introduced at
// 21 and obsoleted at 29 is available; the strict namespace introduced
// at 31 is still unavailable. As in clang 22 and 19. WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android21
//@ strict-diags
//@ diag: 23:1 error "'S' is unavailable: not available on Android"
//@ diag: 18:60 note "'S' has been explicitly marked unavailable here"
//@ diag: 24:11 error "'S' is unavailable: not available on Android"
//@ diag: 18:60 note "'S' has been explicitly marked unavailable here"
//@ diag: 24:31 error "'n' is unavailable: introduced in Android 31 android"
//@ diag: 19:11 note "'n' has been explicitly marked unavailable here"
//@ diag: 24:40 error "'m' is unavailable: not available on Android"
//@ diag: 21:11 note "'m' has been explicitly marked unavailable here"
//@ diag: 24:60 error "'S' is unavailable: not available on Android"
//@ diag: 18:60 note "'S' has been explicitly marked unavailable here"
int a3() __attribute__((availability(android, introduced=21, obsoleted=29, replacement="b")));
struct __attribute__((availability(android, unavailable))) S {};
namespace n __attribute__((availability(android, strict, introduced=31))) { int f(); }
#pragma clang attribute push(__attribute__((availability(android, unavailable))), apply_to = namespace)
namespace m { int g(); }
#pragma clang attribute pop
S s;
int u() { S t; return a3() + n::f() + m::g() + (int)sizeof(S); }
