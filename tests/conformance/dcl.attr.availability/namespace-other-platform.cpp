// An `availability` attribute for a platform other than the target's is
// ignored, as clang ignores it: here iOS, macOS and Fuchsia at android30
// (WP-4305). Functions, variables and types keep their `availability`
// attributes for every platform (bionic's headers carry them on
// functions); the uses here are available at android30.
//@ args: --target=aarch64-linux-android30
//@ strict-diags
namespace acme __attribute__((availability(ios, unavailable))) { int b() { return 2; } }
namespace acme __attribute__((availability(macos, obsoleted=10.1))) { int c() { return 3; } }
namespace acme __attribute__((availability(fuchsia, unavailable))) { int d() { return 4; } }
int f() __attribute__((__availability__(android, strict, introduced=21)));
int f() { return 1; }
extern int v __attribute__((availability(android, introduced=24)));
int v = 1;
struct __attribute__((availability(android, introduced=29))) S { int x; };
#pragma clang attribute push(__attribute__((availability(ios, unavailable))), apply_to=namespace)
namespace other {}
#pragma clang attribute pop
int u() { return acme::b() + acme::c() + acme::d() + f() + v + S{1}.x; }
