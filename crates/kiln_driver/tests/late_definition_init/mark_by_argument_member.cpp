// A pointer to a member function there, and a nested value.
struct S {
  constexpr int f() const;
};
struct H {
  int (S::*p)() const;
};
struct K {
  H h[2];
};
template <K k> constexpr int call() { return (S().*k.h[1].p)(); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = call<K{{{nullptr}, {&S::f}}}>();
int r = X<int>::m;
constexpr int S::f() const { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
