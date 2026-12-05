// WP-4567. A filtered attribute list still triggers [dcl.pre]/5.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ diag: 13:1 error "an attribute list cannot appear here"
//@ diag: 14:1 error "an attribute list cannot appear here"
//@ diag: 17:3 error "an attribute list cannot appear here"
//@ diag: 18:3 error "an attribute list cannot appear here"
//@ diag: 19:3 error "an attribute list cannot appear here"
//@ diag: 20:3 error "an attribute list cannot appear here"

[[]] static_assert(true);
[[foo]] static_assert(true);

void block() {
  [[]] static_assert(true);
  [[foo]] static_assert(true);
  [[deprecated]] static_assert(true);
  [[likely]] static_assert(true);
  static_assert(true);
}
