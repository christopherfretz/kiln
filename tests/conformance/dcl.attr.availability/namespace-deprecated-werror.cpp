// clang's `availability(android, deprecated=24)` on a namespace makes a
// use of it a -Wdeprecated-declarations warning at android30 ("'acme' is
// deprecated: first deprecated in Android 24"), an error under
// -Werror=deprecated-declarations. Until WP-4306, kiln rejects the
// attributed opening itself (WP-4305), so both compilers reject the unit.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30 -Werror=deprecated-declarations
namespace acme __attribute__((availability(android, deprecated=24))) { int b() { return 2; } }
int u() { return acme::b(); }
