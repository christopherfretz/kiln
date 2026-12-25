// The limit for an alias template that `X<int>::first` named before: at level
// 19 its result is reused, and `X<int>::second` has no mark (WP-6112).
constexpr int f();
template <int N> struct Z {
  static constexpr int v = N;
};
template <class T> using Alias = Z<__builtin_constant_p(f() + 0 * sizeof(T))>;
template <class T> using AliasOfAlias = Alias<T>;
template <class T> struct X {
  static int first, second;
};
template <class T> int X<T>::first = Alias<T>::v;
template <class T> int X<T>::second = AliasOfAlias<T>::v;
int r = X<int>::first + X<int>::second;
constexpr int f() { return 7; }
int main() { return X<int>::first + X<int>::second; }
