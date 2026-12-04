// A GNU/Linux target has no `availability` platform: every Android
// attribute leaves its declaration available (WP-4306).
//@ expect: compile-ok
//@ args: --target=aarch64-linux-gnu
//@ strict-diags
void f_unavail() __attribute__((availability(android, unavailable)));
void f_obs() __attribute__((availability(android, obsoleted=1)));
void f_dep() __attribute__((availability(android, deprecated=1)));
void f_strict() __attribute__((availability(android, strict, introduced=99)));
namespace __attribute__((availability(android, unavailable))) ns { int k; }
int use() { f_unavail(); f_obs(); f_dep(); f_strict(); return ns::k; }
