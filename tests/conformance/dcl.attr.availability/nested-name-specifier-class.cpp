// [dcl.attr.deprecated]/4 (WP-4995): clang `availability` attributes
// (`deprecated`, `unavailable`, and `strict, introduced`) on classes named as
// nested-name-specifiers are diagnosed at `::`.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 26:7 warning "'AOuter' is deprecated: first deprecated in Android 21 - old"
//@ diag: 15:77 note "'AOuter' has been explicitly marked deprecated here"
//@ diag: 27:15 warning "'AOuter' is deprecated: first deprecated in Android 21 - old"
//@ diag: 15:77 note "'AOuter' has been explicitly marked deprecated here"
//@ diag: 28:8 error "'AUOuter' is unavailable: not available on Android - gone"
//@ diag: 19:76 note "'AUOuter' has been explicitly marked unavailable here"
//@ diag: 29:8 error "'ASOuter' is unavailable: introduced in Android 31 android"
//@ diag: 22:70 note "'ASOuter' has been explicitly marked unavailable here"
struct __attribute__((availability(android, deprecated=21, message="old"))) AOuter {
  struct M {};
  static int x;
};
struct __attribute__((availability(android, unavailable, message="gone"))) AUOuter {
  struct M {};
};
struct __attribute__((availability(android, strict, introduced=31))) ASOuter {
  struct M {};
};

AOuter::M m1;
int v = AOuter::x;
AUOuter::M m2;
ASOuter::M m3;
