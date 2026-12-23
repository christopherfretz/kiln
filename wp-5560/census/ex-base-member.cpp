using info = decltype(^^int);
template<class T> struct B { int a; };
template<class T> struct D : B<T> { static consteval info r() { return ^^D::a; } };
constexpr info u = D<int>::r();
