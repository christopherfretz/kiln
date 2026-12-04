// `[[clang::availability]]` for another platform before the namespace name
// and `__attribute__((availability))` for the target's after it: clang
// makes the use of the namespace an error ("'acme' is unavailable: not
// available on Android"); kiln diagnoses the use as clang does (WP-4306).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 11:22 error "'acme' is unavailable: not available on Android"
//@ diag: 10:53 note "'acme' has been explicitly marked unavailable here"
namespace [[clang::availability(ios, unavailable)]] acme __attribute__((availability(android, unavailable))) { int b(); }
int u() { return acme::b(); }
