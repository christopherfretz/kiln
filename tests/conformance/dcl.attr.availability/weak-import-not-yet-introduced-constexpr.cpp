// A declaration not yet introduced at the target's API level is a weak
// import (clang `Decl::isWeak`), so its address may be null at run time:
// comparing it with null is not a constant expression, and testing it is
// no tautology. One introduced already is an ordinary declaration. WP-4306.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android31
//@ strict-diags
//@ diag: 14:16 error "constexpr variable 'x' must be initialized by a constant expression"
//@ diag: 14:23 note "comparison against address of weak declaration '&f' can only be performed at runtime"
//@ diag: 15:16 error "constexpr variable 'y' must be initialized by a constant expression"
//@ diag: 15:23 note "comparison against address of weak declaration '&v' can only be performed at runtime"
void f() __attribute__((availability(android, introduced=33)));
extern int v __attribute__((availability(android, introduced=33)));
constexpr bool x = &f != nullptr;
constexpr bool y = &v != nullptr;
void g() __attribute__((availability(android, introduced=29)));
constexpr bool z = &g != nullptr;
static_assert(z);
int t() { return &f ? 1 : 2; }
