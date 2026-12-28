// The default argument of a template asks for the size of a class, and a
// partial specialization is chosen by it. Only the arguments name the class.
constexpr int f();
template <class T> struct B {
  char a[__builtin_constant_p(f() + 0 * sizeof(T)) ? 1 : 2];
};
template <class T, int N = sizeof(T)> struct S {
  enum { v = 1 };
};
template <class T> struct S<T, 1> {
  enum { v = 2 };
};
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = S<B<T>>::v;
int r = X<int>::m;
constexpr int f() { return 7; }
int other = S<B<int>>::v;
int main() { return X<int>::m; }
