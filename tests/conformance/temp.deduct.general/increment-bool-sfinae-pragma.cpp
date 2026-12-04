// [temp.deduct.general]/8: ignoring the extension around a template
// definition leaves a bool increment a substitution failure.
//@ std: c++17
//@ strict-diags

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wincrement-bool"
template<class T> constexpr auto pick(T t, int) -> decltype(t++, 1) { return 1; }
#pragma clang diagnostic pop
constexpr int pick(bool, long) { return 2; }

static_assert(pick(true, 0) == 2);
static_assert(pick(42, 0) == 1);
