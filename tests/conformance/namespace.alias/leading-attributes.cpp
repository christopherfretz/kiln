// WP-4567. A rejected attribute-specifier-seq can have no attribute nodes.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wpedantic
//@ strict-diags
//@ diag: 17:1 error "an attribute list cannot appear here"
//@ diag: 18:1 error "an attribute list cannot appear here"
//@ diag: 19:1 error "an attribute list cannot appear here"
//@ diag: 23:3 error "an attribute list cannot appear here"
//@ diag: 24:3 error "an attribute list cannot appear here"
//@ diag: 25:3 error "an attribute list cannot appear here"
//@ diag: 28:5 warning "unknown attribute 'foo' ignored"
//@ diag: 32:1 error "an attribute list cannot appear here"
//@ diag: 32:9 error "namespace alias cannot be inline"

namespace U { constexpr int value = 3; }
[[]] namespace empty = U;
[[foo]] namespace unknown = U;
[[deprecated]] namespace known = U;
static_assert(empty::value + unknown::value + known::value == 9);

void block() {
  [[]] namespace local_empty = U;
  [[foo]] namespace local_unknown = U;
  [[likely]] namespace local_stmt_attr = U;
  static_assert(local_empty::value + local_unknown::value +
                local_stmt_attr::value == 9);
  [[foo]] int local = 0;
  (void)local;
}

[[foo]] inline namespace both = U;
static_assert(both::value == 3);
