// [temp.constr.atomic]/3: a generic lambda in the type of a non-type parameter of a member template
// of a class template, whose constraint names the parameter `X` of the member
// template. The class's instantiation builds one closure for all uses, and
// the constraint reads the argument of the lambda's own first parameter for
// `X`: right where both have the same size, wrong where they differ. The last
// checks pin that known limit (WP-6185); [temp.constr.decl]/4 wants 4 and 1
// there. A false constraint is not taken for satisfied (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 takes the constraint of `either` for false
//@ skip(gcc): g++ 14 rejects a lambda in the type of a template parameter, g++ 16 gives the right answers where the last checks pin the limit
// 1 where `d` can be called with an int, 4 where it cannot.
template <class D> constexpr int call(D d) {
  if constexpr (requires { d(0); })
    return 1;
  else
    return 4;
}

template <class T> struct S {
  template <class X, decltype([](auto) requires (sizeof(X) == 9) { return 1; }) V = {}> static int no(X) { return call(V); }
  template <class X, decltype([]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 1; }) V = {}> static int yes(X) { return call(V); }
  template <class X, decltype([](auto) requires (sizeof(X) == 1) { return 1; }) V = {}> static int narrow(X) { return call(V); }
  template <class X, decltype([](auto) requires (sizeof(X) == 4 || sizeof(X) == 1) { return 1; }) V = {}> static int either(X) { return call(V); }
};

int main() {
  // False for every type used here.
  if (S<int>::no(int()) != 4 || S<int>::no(char()) != 4) return 1;
  // True for every type used here.
  if (S<int>::either(int()) != 1 || S<int>::either(char()) != 1) return 2;
  // `X` has the size of the lambda's own parameter.
  if (S<int>::yes(int()) != 1 || S<int>::narrow(int()) != 4) return 3;
  // It has not: the limit.
  if (S<int>::yes(char()) != 1 || S<int>::narrow(char()) != 4) return 4;
  return 0;
}
