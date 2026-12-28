// The function is named by a template argument alone, whose value it is.
constexpr int f();
template <int (*P)(), class T> struct C {
  enum { e = __builtin_constant_p(P()) };
};
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = C<f, T>::e ? 1 : 2;
int r = X<int>::m;
constexpr int f() { return 7; }
int main() { return X<int>::m; }
