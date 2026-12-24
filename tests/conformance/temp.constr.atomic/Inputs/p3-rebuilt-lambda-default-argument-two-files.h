#pragma once
template <class D> constexpr int call(D d) { return (int)d(0); }
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T> struct S {
  template <class X, class D = decltype([](auto) requires (sizeof(X) < 9) { return 4; })> static int first(X) { return call(D()); }
  template <class X, class D = decltype([](auto) requires (sizeof(X) < 9) { return 7; })> static int second(X) { return call(D()); }
  template <class X, int D = call(Over{[](auto) requires (sizeof(X) == 4) { return 5; }, [](auto) { return 6; }})> static int third(X) { return D; }
  template <class X, int D = call(Over{[](auto) requires (sizeof(X) == 4) { return 8; }, [](auto) { return 9; }})> static int fourth(X) { return D; }
};
int other();
