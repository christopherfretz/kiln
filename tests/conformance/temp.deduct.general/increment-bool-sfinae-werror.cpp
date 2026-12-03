// [temp.deduct.general]/8: Clang marks the C++17 bool increment
// extension as a substitution failure under every warning mapping.
//@ std: c++17
//@ strict-diags
//@ args: -Werror=increment-bool

template<class T> constexpr auto pick(T t, int) -> decltype(++t, 1) { return 1; }
constexpr int pick(bool, long) { return 2; }

static_assert(pick(true, 0) == 2);
static_assert(pick(42, 0) == 1);
