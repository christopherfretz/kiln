using info = decltype(^^int);
template<class T> struct X { int a; void g(); struct I { int k; }; static consteval info r1() { return ^^X::a; } static consteval info r2() { return ^^X<T>::g; } static consteval info r3() { return ^^I::k; } static consteval info r4() { return ^^I; }
  auto c1() { return &X::a; } auto c3() { return &I::k; } };
constexpr info u[] = { X<int>::r1(), X<int>::r2(), X<int>::r3(), X<int>::r4() };
auto z1 = X<int>().c1(); auto z3 = X<int>().c3();
