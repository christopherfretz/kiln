// WP-4533 and WP-4551: recover a namespace alias after diagnosing its specifiers.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ requires: clang<22
//@ diag: 11:14 error "attributes cannot be specified on namespace alias"
//@ diag: 14:19 error "attributes cannot be specified on namespace alias"
//@ diag: 17:25 error "attributes cannot be specified on namespace alias"
namespace U { constexpr int value = 3; }
namespace al [[deprecated]] = U;
static_assert(al::value == 3);
void scoped() {
  namespace local [[deprecated]] = U;
  static_assert(local::value == 3);
}
namespace [[foo]] mixed [[deprecated]] = U;
static_assert(mixed::value == 3);
