// [temp.spec.partial.match]: a redeclared class template partial specialization
// whose requires-clause sees the same overload set at both declarations still
// matches the partial specialization.
//@ std: c++20
//@ expect: compile-ok
char f(int);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
#ifdef B
long f(long);
#endif
template <class T> requires (sizeof(f(T())) == 1) struct P<T*> { static constexpr int v = 1; };
#ifdef B
static_assert(P<long*>::v == 0);
#else
static_assert(P<long*>::v == 1);
#endif
