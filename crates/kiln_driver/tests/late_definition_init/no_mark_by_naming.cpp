// `S<T, 1>` is chosen for the size of `B<T>`, which is computed for the default
// argument. The definition of `v` only names `B` as an argument then, and the
// static local has no mark for the array bound in it.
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
template <class T> int g() {
  static int v = S<B<T>>::v;
  return v;
}
int r = g<int>();
constexpr int f() { return 7; }
int other = S<B<int>>::v;
int main() { return g<int>(); }
