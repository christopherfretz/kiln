// What an alias template named as a template argument stands for is not
// followed: the array's bound asks about a function defined later.
constexpr int f();
template <class T> using Alias = char[__builtin_constant_p(f() + 0 * sizeof(T)) ? 1 : 2];
template <template <class> class A, class T> constexpr int size_of() { return sizeof(A<T>); }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = size_of<Alias, T>();
int r = X<int>::m;
constexpr int f() { return 7; }
int main() { return X<int>::m; }
