// clang `mergeAvailabilityAttr` (WP-4306): a second `availability` for
// the same platform on a declaration, or on a redeclaration, merges with
// the first. Conflicting versions (or `unavailable`) warn at the first
// and drop both; versions out of order (introduced <= deprecated <=
// obsoleted) warn and drop the attribute; compatible ones combine, a
// redeclaration inheriting the earlier attribute (the note then names the
// declaration that wrote it). An explicit attribute wins over one from
// `#pragma clang attribute`; a `deprecated` attribute's note is at the
// attribute; one added after a definition is ignored with a warning.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 47:26 warning "availability does not match previous declaration"
//@ diag: 47:80 note "previous attribute is here"
//@ diag: 49:26 warning "feature cannot be deprecated in Android version 10 before it was introduced in version 20; attribute ignored"
//@ diag: 50:26 warning "feature cannot be deprecated in Android version 10 before it was introduced in version 20; attribute ignored"
//@ diag: 51:26 warning "feature cannot be obsoleted in Android version 10 before it was deprecated in version 20; attribute ignored"
//@ diag: 52:26 warning "feature cannot be obsoleted in Android version 10 before it was introduced in version 20; attribute ignored"
//@ diag: 53:64 warning "feature cannot be obsoleted in Android version 15 before it was deprecated in version 20; attribute ignored"
//@ diag: 54:26 warning "availability does not match previous declaration"
//@ diag: 54:62 note "previous attribute is here"
//@ diag: 57:26 warning "availability does not match previous declaration"
//@ diag: 56:26 note "previous attribute is here"
//@ diag: 65:26 warning "feature cannot be deprecated in Android version 10 before it was introduced in version 20; attribute ignored"
//@ diag: 69:26 warning "attribute declaration must precede definition"
//@ diag: 68:6 note "previous definition is here"
//@ diag: 77:9 warning "'m2' is deprecated: first deprecated in Android 20"
//@ diag: 48:6 note "'m2' has been explicitly marked deprecated here"
//@ diag: 77:39 error "'m7' is unavailable: obsoleted in Android 15"
//@ diag: 53:6 note "'m7' has been explicitly marked unavailable here"
//@ diag: 77:51 warning "'m9' is deprecated: first deprecated in Android 10"
//@ diag: 55:6 note "'m9' has been explicitly marked deprecated here"
//@ diag: 78:9 warning "'r2' is deprecated: first deprecated in Android 25"
//@ diag: 58:6 note "'r2' has been explicitly marked deprecated here"
//@ diag: 78:15 error "'r3' is unavailable: not available on Android"
//@ diag: 61:6 note "'r3' has been explicitly marked unavailable here"
//@ diag: 78:21 warning "'r4' is deprecated: first deprecated in Android 25"
//@ diag: 63:80 note "'r4' has been explicitly marked deprecated here"
//@ diag: 78:33 warning "'r6' is deprecated: first deprecated in Android 29 - second"
//@ diag: 67:6 note "'r6' has been explicitly marked deprecated here"
//@ diag: 79:3 warning "'R8' is deprecated: first deprecated in Android 21"
//@ diag: 70:62 note "'R8' has been explicitly marked deprecated here"
//@ diag: 80:3 error "'g1' is unavailable: not available on Android"
//@ diag: 73:6 note "'g1' has been explicitly marked unavailable here"
//@ diag: 80:9 warning "'g2' is deprecated: first deprecated in Android 21"
//@ diag: 74:6 note "'g2' has been explicitly marked deprecated here"
void m1() __attribute__((availability(android, introduced=10))) __attribute__((availability(android, introduced=11)));
void m2() __attribute__((availability(android, introduced=10))) __attribute__((availability(android, deprecated=20)));
void m3() __attribute__((availability(android, introduced=20))) __attribute__((availability(android, deprecated=10)));
void m4() __attribute__((availability(android, introduced=20, deprecated=10)));
void m5() __attribute__((availability(android, deprecated=20, obsoleted=10)));
void m6() __attribute__((availability(android, introduced=20, obsoleted=10)));
void m7() __attribute__((availability(android, introduced=10), availability(android, deprecated=20), availability(android, obsoleted=15)));
void m8() __attribute__((availability(android, unavailable), availability(android, deprecated=20)));
void m9() __attribute__((availability(android, deprecated=10), availability(ios, unavailable), availability(android, deprecated=10, message="again")));
void r1() __attribute__((availability(android, obsoleted=29)));
void r1() __attribute__((availability(android, obsoleted=28)));
void r2() __attribute__((availability(android, introduced=10)));
void r2() __attribute__((availability(android, deprecated=25)));
void r2();
void r3() __attribute__((availability(android, unavailable)));
void r3();
void r4() __attribute__((availability(android, deprecated=25))) __attribute__((deprecated("old")));
void r5() __attribute__((availability(android, introduced=20)));
void r5() __attribute__((availability(android, deprecated=10)));
void r6() __attribute__((availability(android, deprecated=29, message="first")));
void r6() __attribute__((availability(android, deprecated=29, message="second")));
void r7() {}
void r7() __attribute__((availability(android, unavailable)));
struct __attribute__((availability(android, deprecated=21))) R8;
struct R8 {};
#pragma clang attribute push(__attribute__((availability(android, unavailable))), apply_to=function)
void g1();
void g2() __attribute__((availability(android, deprecated=21)));
#pragma clang attribute pop
int use() {
  m1(); m2(); m3(); m4(); m5(); m6(); m7(); m8(); m9();
  r1(); r2(); r3(); r4(); r5(); r6(); r7();
  R8 *p = nullptr;
  g1(); g2();
  return 0;
}
