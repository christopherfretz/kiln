// `__attribute__((availability))` after an inline namespace's name,
// naming the target's platform: clang makes the use of the namespace an
// error ("'acme' is unavailable: not available on Android"); kiln
// rejects the opening (WP-4305, until WP-4306). Both reject the unit.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
inline namespace acme __attribute__((availability(android, unavailable))) { int b(); }
int u() { return acme::b(); }
