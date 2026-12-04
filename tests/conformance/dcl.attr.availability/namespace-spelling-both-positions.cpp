// `[[clang::availability]]` for another platform before the namespace
// name and `__attribute__((availability))` for the target's after it:
// clang makes the use of the namespace an error ("'acme' is unavailable:
// not available on Android"); kiln rejects the opening (WP-4305, until
// WP-4306). Both reject the unit.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
namespace [[clang::availability(ios, unavailable)]] acme __attribute__((availability(android, unavailable))) { int b(); }
int u() { return acme::b(); }
