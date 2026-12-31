// [temp.inst]/8: evaluation through fp first instantiates f while P is incomplete.
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang leaves f undefined at the assertion (WP-484)
//@ diag: 7:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
template<class T> constexpr int f(T* p);
constexpr auto fp = &f<P>;
template<class T> constexpr int f(T* p) { if (p) bad<T>(); return 1; }
static_assert(fp(nullptr) == 1);
struct P {};
