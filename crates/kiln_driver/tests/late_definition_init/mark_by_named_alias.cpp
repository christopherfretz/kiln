// The alias template is named by a template argument alone, and what it stands
// for was formed before: `computed` sees nothing.
constexpr int f();
template <class T> struct Q {
  using t = char[__builtin_constant_p(f() + 0 * sizeof(T)) ? 1 : 2];
};
template <class T> using Alias = typename Q<T>::t;
template <template <class> class A, class T> constexpr int size_of() { return sizeof(A<T>); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = size_of<Alias, T>();
int r = X<int>::m;
constexpr int f() { return 7; }
int other = sizeof(Q<int>::t);
int main() { return X<int>::m; }
