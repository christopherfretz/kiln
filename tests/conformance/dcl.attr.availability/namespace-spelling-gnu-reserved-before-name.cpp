// `__attribute__((__availability__))` before the namespace name, naming
// the target's platform: clang makes the use of the namespace an error
// ("'acme' is unavailable: not available on Android"); kiln diagnoses the
// use as clang does (WP-4306).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 11:22 error "'acme' is unavailable: not available on Android"
//@ diag: 10:67 note "'acme' has been explicitly marked unavailable here"
namespace __attribute__((__availability__(android, unavailable))) acme { int b(); }
int u() { return acme::b(); }
