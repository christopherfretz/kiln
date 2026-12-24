// [temp.constr.atomic]/3: a generic lambda in the declared type of a member variable template
// of a class template, whose constraint names the parameter `X` of the member
// template. The class's instantiation builds one closure for all uses, and
// the constraint reads the argument of the lambda's own first parameter for
// `X`: right where both have the same size, wrong where they differ. The last
// checks pin that known limit (WP-6185); [temp.constr.decl]/4 wants 4 and 1
// there. A false constraint is not taken for satisfied (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 take the constraint of `either` for false
//@ skip(gcc): g++ 14 and 16 give the right answers where the last checks pin the limit
// 1 where `d` can be called with an int, 4 where it cannot.
template <class D> constexpr int call(D d) {
  if constexpr (requires { d(0); })
    return 1;
  else
    return 4;
}

template <class T> struct S {
  template <class X> static constexpr decltype([](auto) requires (sizeof(X) == 9) { return 1; }) no = {};
  template <class X> static constexpr decltype([]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 1; }) yes = {};
  template <class X> static constexpr decltype([](auto) requires (sizeof(X) == 1) { return 1; }) narrow = {};
  template <class X> static constexpr decltype([](auto) requires (sizeof(X) == 4 || sizeof(X) == 1) { return 1; }) either = {};
};

int main() {
  // False for every type used here.
  if (call(S<int>::no<int>) != 4 || call(S<int>::no<char>) != 4) return 1;
  // True for every type used here.
  if (call(S<int>::either<int>) != 1 || call(S<int>::either<char>) != 1) return 2;
  // `X` has the size of the lambda's own parameter.
  if (call(S<int>::yes<int>) != 1 || call(S<int>::narrow<int>) != 4) return 3;
  // It has not: the limit.
  if (call(S<int>::yes<char>) != 1 || call(S<int>::narrow<char>) != 4) return 4;
  return 0;
}
