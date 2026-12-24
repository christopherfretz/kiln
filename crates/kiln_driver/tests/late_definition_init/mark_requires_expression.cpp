// What a requires-expression of a template checked when it was substituted is not kept: 1 in clang and kiln, 2 in g++.
template <class T> struct A {
  struct I;
  static constexpr int g() { return requires { sizeof(I); } ? 1 : 2; }
};
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = A<T>::g();
int r = X<int>::m;
template <class T> struct A<T>::I {};
int main() { return X<int>::m; }
