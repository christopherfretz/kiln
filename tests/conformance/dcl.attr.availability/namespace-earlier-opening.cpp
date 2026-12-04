// Only the first opening of `legacy` carries `availability(android,
// unavailable)`; the use finds the later, unattributed opening, so clang
// accepts the unit (a reopening does not inherit a namespace's
// attributes). Until WP-4306 implements that rule for `availability`,
// kiln fails closed on any opening that carries one for the target's
// platform (WP-4305).
//@ skip(clang): clang accepts this unit; kiln fails closed until WP-4306
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 12:33 error "'availability' attribute on a namespace is not supported yet"
namespace legacy __attribute__((availability(android, unavailable))) { int a() { return 1; } }
namespace legacy { int b() { return 2; } }
int u() { return legacy::b(); }
