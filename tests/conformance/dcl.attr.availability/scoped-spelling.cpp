// The C++11 spellings of clang's `availability` attribute (WP-4306),
// `[[clang::availability]]` and `[[_Clang::availability]]`: as for every
// attribute clang parses with `ParseAvailabilityAttribute`, a diagnostic
// about the attribute points at its name, not at its scope.
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 13:10 warning "availability does not match previous declaration"
//@ diag: 13:58 note "previous attribute is here"
//@ diag: 14:10 warning "feature cannot be deprecated in Android version 10 before it was introduced in version 20; attribute ignored"
//@ diag: 16:10 warning "only 'unavailable' and 'deprecated' are supported for Swift availability"
//@ diag: 17:11 warning "'m3' is deprecated: first deprecated in Android 1"
//@ diag: 15:54 note "'m3' has been explicitly marked deprecated here"
[[clang::availability(android, introduced=10)]] [[clang::availability(android, introduced=11)]] void m1();
[[clang::availability(android, introduced=20, deprecated=10)]] void m2();
[[_Clang::availability(android, deprecated=1)]] void m3();
[[clang::availability(swift, introduced=1)]] void m4();
int u() { m3(); return 0; }
