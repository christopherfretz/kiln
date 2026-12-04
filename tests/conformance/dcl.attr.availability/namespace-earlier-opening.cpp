// Only the first opening of `legacy` carries `availability(android,
// unavailable)`; the use finds the later, unattributed opening, so clang
// accepts the unit (a reopening does not inherit a namespace's
// attributes). kiln accepts it too (WP-4306).
//@ args: --target=aarch64-linux-android30
//@ strict-diags
namespace legacy __attribute__((availability(android, unavailable))) { int a() { return 1; } }
namespace legacy { int b() { return 2; } }
int u() { return legacy::b(); }
