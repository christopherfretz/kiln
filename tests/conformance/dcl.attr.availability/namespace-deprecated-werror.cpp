// clang's `availability(android, deprecated=24)` on a namespace makes a
// use of it a -Wdeprecated-declarations warning at android30 ("'acme' is
// deprecated: first deprecated in Android 24"), an error under
// -Werror=deprecated-declarations. kiln diagnoses the use as clang does
// (WP-4306).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30 -Werror=deprecated-declarations
//@ strict-diags
//@ diag: 12:22 error "'acme' is deprecated: first deprecated in Android 24"
//@ diag: 11:11 note "'acme' has been explicitly marked deprecated here"
namespace acme __attribute__((availability(android, deprecated=24))) { int b() { return 2; } }
int u() { return acme::b(); }
