struct S { int size; };
struct No {};
template <class P> concept C = requires(P p) { p->size; };
template <class T, decltype([](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)) V = 1> constexpr int f(int) { return V; }
template <class T> constexpr int f(...) { return 0; }
template <class T, decltype([](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)) V = 1> struct A { static constexpr int v = V; };
template <class T, decltype([](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)) V = 1> constexpr int var = V;
template <class T, int = 1> struct M { static constexpr int v = 0; };
template <class T> struct M<T, [](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)> { static constexpr int v = 1; };
template <class T, int = 1> constexpr int part = 0;
template <class T> constexpr int part<T, [](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)> = 1;
inline int use() { return f<S>(0) + f<S>(0) + f<No>(0) + A<S>::v + var<S> + M<S>::v + part<S>; }
