// Deduction from an address-space lvalue across a C++20 module boundary
// (WP-3800; verified under --bmi-kind 1, --bmi-kind 2, and --bmi-image).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ module: as_deduction=Inputs/as-deduction.cppm
import as_deduction;

static_assert(n == 1);
static_assert(nr == 1);
static_assert(np == 1);

auto local_copy = ev;
static_assert(__is_same(decltype(local_copy), int));
static_assert(__is_same(decltype(ded(ev))::type, int));
auto &local_ref = ev;
static_assert(__is_same(decltype(local_ref), __attribute__((address_space(1))) int &));
auto *local_ptr = &ev;
static_assert(__is_same(decltype(local_ptr), __attribute__((address_space(1))) int *));
