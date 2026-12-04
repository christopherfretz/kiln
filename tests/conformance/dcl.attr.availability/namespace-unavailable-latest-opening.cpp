// clang's `availability(android, unavailable)` on the latest opening of a
// namespace makes a use of it through that opening an error at android30
// ("'acme' is unavailable: not available on Android"). kiln diagnoses the
// use as clang does (WP-4306).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 12:22 error "'acme' is unavailable: not available on Android"
//@ diag: 11:11 note "'acme' has been explicitly marked unavailable here"
namespace acme { int a() { return 1; } }
namespace acme __attribute__((availability(android, unavailable))) { int b() { return 2; } }
int u() { return acme::b(); }
