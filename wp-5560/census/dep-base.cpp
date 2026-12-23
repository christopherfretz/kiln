using info = decltype(^^int);
template<class T> struct B { int a; int g(); };
template<class T> struct D : B<T> { static consteval info r1() { return ^^D::a; } auto c1() { return &D::a; } };
constexpr info u = D<int>::r1();
auto z = D<int>().c1();
