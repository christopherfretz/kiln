// WP-4568. The diagnostic is at 'inline' and the alias target still resolves.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ diag: 11:1 error "namespace alias cannot be inline"
//@ diag: 15:3 error "namespace alias cannot be inline"
//@ diag: 16:20 error "attributes cannot be specified on namespace alias"
//@ diag: 16:3 error "namespace alias cannot be inline"
namespace U { constexpr int value = 3; }
inline namespace bad = U;
static_assert(bad::value == 3);

void block() {
  inline namespace local = U;
  inline namespace [[]] attr = U;
  static_assert(local::value + attr::value == 6);
}

inline namespace valid_definition { constexpr int other = 5; }
namespace valid_alias = U;
static_assert(valid_alias::value + other == 8);
