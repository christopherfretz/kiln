// [temp.deduct.general]/8: converting a string literal to char* in a
// dependent expression is a substitution failure in C++11 and later.
//@ std: c++17
//@ args: -Werror=writable-strings
//@ strict-diags

struct Callable { void operator()(char*) const; };
template<class T> constexpr auto pick(int) -> decltype(T{}("input"), 1) { return 1; }
template<class T> constexpr int pick(long) { return 2; }

static_assert(pick<Callable>(0) == 2);
