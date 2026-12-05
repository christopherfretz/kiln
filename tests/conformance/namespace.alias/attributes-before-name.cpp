// WP-4551. Even a prefix that produces no attribute nodes is rejected.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ diag: 18:11 error "attributes cannot be specified on namespace alias"
//@ diag: 19:11 error "attributes cannot be specified on namespace alias"
//@ diag: 20:11 error "attributes cannot be specified on namespace alias"
//@ diag: 21:11 error "attributes cannot be specified on namespace alias"
//@ diag: 22:11 error "attributes cannot be specified on namespace alias"
//@ diag: 23:11 error "attributes cannot be specified on namespace alias"
//@ diag: 27:13 error "attributes cannot be specified on namespace alias"
//@ diag: 28:13 error "attributes cannot be specified on namespace alias"
//@ diag: 32:13 warning "unknown attribute 'foo' ignored"
//@ diag: 37:15 error "attributes cannot be specified on namespace alias"
//@ diag: 36:22 warning "unknown attribute 'outer_unknown' ignored"
namespace U { constexpr int value = 3; }
namespace [[foo]] unknown = U;
namespace [[]] empty = U;
namespace [[]] [[foo]] chained = U;
namespace __attribute__((unknown_gnu)) gnu_unknown = U;
namespace __attribute__(()) gnu_empty = U;
namespace alignas(8) aligned = U;
static_assert(unknown::value + empty::value + chained::value == 9);
static_assert(gnu_unknown::value + gnu_empty::value + aligned::value == 9);
void scoped() {
  namespace [[foo]] local_unknown = U;
  namespace [[]] local_empty = U;
  static_assert(local_unknown::value + local_empty::value == 6);
}

namespace [[foo]] definition {}
namespace [[]] empty_definition {}

void with_outer_attributes() {
  int __attribute__((outer_unknown, aligned(__extension__ ({
    namespace [[foo]] nested = U;
    static_assert(nested::value == 3);
    8;
  })))) i;
  (void)i;
}
