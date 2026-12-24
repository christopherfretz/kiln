// What a value of class type in a template argument points to is reached.
constexpr int f();
struct H {
  int (*p)();
};
template <H h> constexpr int call() { return h.p(); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = call<H{f}>();
int r = X<int>::m;
constexpr int f() { return __builtin_is_constant_evaluated() ? 1 : 2; }
int main() { return X<int>::m; }
