// [over.match.class.deduct]/1: the implicit guides of a member class template
// with a placeholder-type constant parameter (`auto N = 0`), whose
// constructor names `N` in its requires-clause.
//@ std: c++20
//@ expect: run
struct X {};
template <class O> struct Size {
  template <class T, auto N = 0> struct I { I(T) requires(sizeof(N) != 0) {} };
};
template <class O> struct Value {
  template <class T, auto N = 0> struct I { I(T) requires(N == 0) {} };
};
template <class O> struct No {
  template <class T, auto N = 0> struct I { I(T) requires(N == sizeof(O)) {} };
};
template <class O> auto pick(int) -> decltype(typename No<O>::I(X{}), 1) { return 1; }
template <class O> int pick(long) { return 2; }
X x;
int main() {
  Size<int>::I s{x};
  Value<int>::I v{x};
  static_assert(__is_same(decltype(s), Size<int>::I<X, 0>));
  static_assert(__is_same(decltype(v), Value<int>::I<X, 0>));
  if (pick<int>(0) != 2) return 1;
}
