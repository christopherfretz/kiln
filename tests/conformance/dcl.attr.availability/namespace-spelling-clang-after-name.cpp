// `[[clang::availability]]` naming the target's platform after the
// namespace name: clang 19 accepts it there and makes the use of the
// namespace an error ("'acme' is unavailable: not available on Android"),
// clang 22 rejects the position ("an attribute list cannot appear here").
// Kiln accepts the placement and diagnoses the unavailable namespace at
// its use in both compatibility modes (WP-4306, WP-4533).
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
namespace acme [[clang::availability(android, unavailable)]] { int b(); }
int u() { return acme::b(); }
