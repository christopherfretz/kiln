// WP-4533: recover a namespace alias after diagnosing its specifiers.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ requires: clang>=22
//@ diag: 10:14 error "an attribute list cannot appear here"
//@ diag: 13:19 error "an attribute list cannot appear here"
namespace U { constexpr int value = 3; }
namespace al [[deprecated]] = U;
static_assert(al::value == 3);
void scoped() {
  namespace local [[deprecated]] = U;
  static_assert(local::value == 3);
}
