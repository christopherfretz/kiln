// clang's `availability(android, obsoleted=29)` on a namespace makes a use
// of it an error at android30 ("'acme' is unavailable: obsoleted in
// Android 29"). kiln diagnoses the use as clang does (WP-4306).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 10:22 error "'acme' is unavailable: obsoleted in Android 29"
//@ diag: 9:11 note "'acme' has been explicitly marked unavailable here"
namespace acme __attribute__((availability(android, obsoleted=29))) { int b() { return 2; } }
int u() { return acme::b(); }
