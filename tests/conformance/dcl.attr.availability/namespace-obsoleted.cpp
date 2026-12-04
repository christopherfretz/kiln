// clang's `availability(android, obsoleted=29)` on a namespace makes a use
// of it an error at android30 ("'acme' is unavailable: obsoleted in
// Android 29"). Until WP-4306, kiln rejects the attributed opening
// itself (WP-4305), so both compilers reject the unit.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
namespace acme __attribute__((availability(android, obsoleted=29))) { int b() { return 2; } }
int u() { return acme::b(); }
