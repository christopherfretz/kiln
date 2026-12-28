// `R<int>` was formed for another variable. The type that `m` names has the
// function as the value of a template argument, and nothing else names it.
constexpr int f();
template <int (*P)()> struct Q {};
template <bool, class T> struct If {
  typedef char t;
};
template <class T> struct If<true, T> {
  typedef T t;
};
template <class T> struct R {
  typedef typename If<__builtin_constant_p(f() + 0 * sizeof(T)), Q<f>>::t t;
};
int h() { return 5; }
template <class T> int other = sizeof(typename R<T>::t);
int q = other<int>;
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = __is_same(typename R<T>::t, Q<f>) ? 1 : h();
int r = X<int>::m;
constexpr int f() { return 7; }
int main() { return X<int>::m; }
