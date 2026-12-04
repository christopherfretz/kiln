// On a GNU/Linux target no platform is active: clang ignores every
// `availability` attribute, an Android one on a namespace included, and
// so does kiln (WP-4305).
//@ args: --target=aarch64-linux-gnu
//@ strict-diags
namespace acme __attribute__((availability(android, unavailable))) { int b() { return 2; } }
namespace acme __attribute__((availability(android, deprecated=24))) { int c() { return 3; } }
int u() { return acme::b() + acme::c(); }
