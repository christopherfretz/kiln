// The limit: another declaration computed the constant, and what is left of it
// here is a type, or the choice of an overload (WP-6112).
constexpr int f();
template <bool B> struct Pick { using t = char; };
template <> struct Pick<true> { using t = int; };
template <class T> struct Q {
  enum E : typename Pick<__builtin_constant_p(f() + 0 * sizeof(T))>::t { v };
  using t = typename Pick<__builtin_constant_p(f() + 0 * sizeof(T))>::t;
  explicit(__builtin_constant_p(f() + 0 * sizeof(T))) constexpr Q(int) {}
};
template <class T> constexpr int g(Q<T>) { return 0; }
template <class T> constexpr int g(...) { return 1; }
template <class T> struct X {
  static int underlying, member, overload;
};
template <class T> int X<T>::underlying = __is_same(__underlying_type(typename Q<T>::E), int);
template <class T> int X<T>::member = __is_same(typename Q<T>::t, int);
template <class T> int X<T>::overload = g<T>(3);
int r = X<int>::underlying + X<int>::member + X<int>::overload;
constexpr int f() { return 7; }
Q<int> other(1);
int main() { return X<int>::underlying + X<int>::member * 2 + X<int>::overload * 4; }
