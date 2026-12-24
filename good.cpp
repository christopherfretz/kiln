template <class...> using V = void;
struct A { int x; };
template <class> int g();
template <class T, bool B = (&g<void> != nullptr)> struct S { static constexpr int n = 1; };
template <class T> int f(T, bool b = &g<void> != nullptr) { return b; }
int v = S<A>::n;
int w = f(A{});
