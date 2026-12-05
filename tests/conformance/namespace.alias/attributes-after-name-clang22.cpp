// WP-4533 and WP-4551: recover a namespace alias after diagnosing its specifiers.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ requires: clang>=22
//@ diag: 12:14 error "an attribute list cannot appear here"
//@ diag: 15:19 error "an attribute list cannot appear here"
//@ diag: 18:25 error "an attribute list cannot appear here"
//@ diag: 18:11 error "attributes cannot be specified on namespace alias"
namespace U { constexpr int value = 3; }
namespace al [[deprecated]] = U;
static_assert(al::value == 3);
void scoped() {
  namespace local [[deprecated]] = U;
  static_assert(local::value == 3);
}
namespace [[foo]] mixed [[deprecated]] = U;
static_assert(mixed::value == 3);
