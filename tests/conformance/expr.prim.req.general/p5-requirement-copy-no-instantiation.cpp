// [expr.prim.req.general]/5: the requirements are substituted in order, up to
// the first that is not satisfied. While one on `T` is not known yet, one
// behind it on the enclosing template's argument does not instantiate
// `Bad<int>`, whose definition is ill-formed; clang 19 and 22 do.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): instantiates Bad<int> for a requirement behind one not known yet
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class T> struct Bad {
  static_assert(sizeof(T) == 0);
  static constexpr bool v = true;
};
template <class O> struct M {
  template <class T> using Member = V<requires { requires sizeof(T) == 1; requires O::v; }>;
  template <class T> using Size = V<requires { requires sizeof(T) == 1; requires sizeof(O) == 1; }>;
};
template <class T> int member(typename M<Bad<int>>::template Member<T> *) { return 1; }
template <class T> int size(typename M<Bad<int>>::template Size<T> *) { return 1; }
// `sizeof(Z) == 1` is false: nothing asks for `O::v`.
int a = member<Z>(static_cast<V<false> *>(nullptr));
int b = size<Z>(static_cast<V<false> *>(nullptr));
static_assert(!M<Bad<int>>::Member<Z>::v);
