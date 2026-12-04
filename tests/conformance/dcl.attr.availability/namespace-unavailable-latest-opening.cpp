// clang's `availability(android, unavailable)` on the latest opening of a
// namespace makes a use of it through that opening an error at
// android30 ("'acme' is unavailable: not available on Android"). Until
// WP-4306 implements the attribute, kiln rejects the attributed opening
// itself (WP-4305), so both compilers reject the unit.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
namespace acme { int a() { return 1; } }
namespace acme __attribute__((availability(android, unavailable))) { int b() { return 2; } }
int u() { return acme::b(); }
