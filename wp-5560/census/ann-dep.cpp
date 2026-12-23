using info = decltype(^^int);
template<class T> struct X { [[=^^T::a]] int m; [[=T::k]] int n; };
struct S { int a; static constexpr int k = 1; };
X<S> x;
template<class T> [[=^^T::a]] void g(); void h() { g<S>(); }
