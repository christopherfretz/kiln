// [temp.constr.atomic]/3: a constrained lambda in the return type of a generic
// lambda that itself stands in the type of a member alias template or in a
// default template argument of a member template. The outer lambda's parameter
// `Y` is known in the call; a false constraint on it, or on the member
// template's `X` in the alias, must choose the other overload (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on this program
//@ skip(gcc): g++ 13 rejects this program and g++ 14 crashes on it; g++ 16.1 passes
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
struct One {
  char c[1];
};
struct Four {
  char c[4];
};

template <class T> struct S {
  template <class X> using inner = decltype([]<class Y>(Y) -> decltype(Over{[](short) requires (sizeof(Y) == 4) { return One(); }, [](...) { return Four(); }}(short())) { return {}; });
  template <class X> using never = decltype([]<class Y>(Y) -> decltype(Over{[]<class Q>(Q) requires (sizeof(X) == 9) { return One(); }, [](...) { return Four(); }}(short())) { return {}; });
  template <class X, class D = decltype([]<class Y>(Y) -> decltype(Over{[]<class Q>(Q) requires (sizeof(Y) == 8) { return One(); }, [](...) { return Four(); }}(short())) { return {}; })> static int own(X) { return sizeof(D()(0LL)) * 10 + sizeof(D()(0)); }
};

int main() {
  if (sizeof(S<int>::inner<int>()(0)) != 1 || sizeof(S<int>::inner<int>()(0LL)) != 4) return 1;
  if (sizeof(S<int>::never<int>()(0LL)) != 4 || sizeof(S<int>::never<char>()(0)) != 4) return 2;
  if (S<int>::own(1) != 14 || S<int>::own('a') != 14) return 3;
  return 0;
}
