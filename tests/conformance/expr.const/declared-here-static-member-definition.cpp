// [expr.const]/5.9, [basic.def]/2.4: a static data member declared in its
// class without `inline` is not a definition even with an initializer, so
// the "declared here" note on a read of one that is not usable names the
// out-of-class definition (clang `findCompleteObject` takes
// `getDefinition()`); kiln named the in-class declaration before the
// definition query was shared (WP-3851).
//@ std: c++20
//@ args: -Wno-static-float-init
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:18 error "constexpr variable 'y' must be initialized by a constant expression"
//@ diag: 16:22 note "read of non-constexpr variable 'd' is not allowed in a constant expression"
//@ diag: 15:17 note "declared here"
struct S { static const double d = 1.0; };
const double S::d;
constexpr double y = S::d;
