// Uses inside an unavailable or deprecated context (clang
// `ShouldDiagnoseAvailabilityInContext`, with `availability`'s verdicts;
// WP-4306): a deprecated use is not warned inside a deprecated or
// unavailable declaration (or a declaration nested in one), an
// unavailable use only inside an unavailable one. A context that is only
// not yet introduced suppresses neither.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 22:74 error "'gone' is unavailable: not available on Android"
//@ diag: 21:6 note "'gone' has been explicitly marked unavailable here"
//@ diag: 24:67 warning "'dep' is deprecated: first deprecated in Android 20"
//@ diag: 20:6 note "'dep' has been explicitly marked deprecated here"
//@ diag: 24:74 error "'gone' is unavailable: not available on Android"
//@ diag: 21:6 note "'gone' has been explicitly marked unavailable here"
//@ diag: 25:35 error "'gone' is unavailable: not available on Android"
//@ diag: 21:6 note "'gone' has been explicitly marked unavailable here"
//@ diag: 27:83 error "'gone' is unavailable: not available on Android"
//@ diag: 21:6 note "'gone' has been explicitly marked unavailable here"
void dep() __attribute__((availability(android, deprecated=20)));
void gone() __attribute__((availability(android, unavailable)));
void c1() __attribute__((availability(android, deprecated=25))) { dep(); gone(); }
void c2() __attribute__((availability(android, obsoleted=25))) { dep(); gone(); }
void c3() __attribute__((availability(android, introduced=31))) { dep(); gone(); }
[[deprecated]] void c4() { dep(); gone(); }
void c5() __attribute__((unavailable)) { dep(); gone(); }
struct __attribute__((availability(android, deprecated=1))) C { void m() { dep(); gone(); } };
namespace __attribute__((availability(android, unavailable))) N { void f() { dep(); gone(); } }
int v __attribute__((availability(android, deprecated=29))) = (dep(), 0);
namespace q { void h(); }
using q::h;
void use() { h(); }
