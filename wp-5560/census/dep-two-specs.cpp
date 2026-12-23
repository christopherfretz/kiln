using info = decltype(^^int);
template<class T> consteval info a1() { return ^^T::a; }
template<class T> auto c1() { return &T::a; }
struct S { int a; }; struct R { int a; }; struct B { int a; }; struct D : B { };
constexpr info u[] = { a1<S>(), a1<R>(), a1<D>() };
auto z1 = c1<S>(); auto z2 = c1<R>(); auto z3 = c1<D>();
