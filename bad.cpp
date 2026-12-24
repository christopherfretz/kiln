template <class...> using V = void;
struct A { int x; };
template <class> int g();
template <class T, bool B = (&g<V<decltype(T::x)>> != nullptr)> struct S { static constexpr int n = 1; };
template <class T> int f(T, bool b = &g<V<decltype(T::x)>> != nullptr) { return b; }
int v = S<A>::n;
int w = f(A{});
