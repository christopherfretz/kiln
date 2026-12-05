// A function overload set remains available for explicit specialization.
//@ expect: compile-ok
//@ std: c++20

namespace Overload {
template<class T> constexpr int f(T) { return 1; }
inline namespace I { template<class T> constexpr int f(T *) { return 2; } }
}
template<> constexpr int Overload::f<int>(int) { return 3; }
template<> constexpr int Overload::f(int *) { return 4; }
static_assert(Overload::f(0) == 3);
static_assert(Overload::f((int *)nullptr) == 4);
