// Closure linkage and numbering in templated contexts ([basic.link]/15,
// [basic.def.odr]/15, [expr.prim.lambda.closure]/2; Itanium §5.1.8;
// spec/sema-lambda.md §3.5, spec/abi.md §8.9; WP-3942), IR-exact against
// clang on both triples:
// - a lambda in the out-of-class definition of a class template's (or
//   partial specialization's, or member class's) static data member is
//   numbered with that member as its context declaration and is
//   `linkonce_odr` (`_ZNK2TCIiE1cMUlvE_clEv`), not an internal `$_N`;
// - a lambda in a variable template's or member variable template's
//   initializer, instantiated with a TU-local argument, is `internal`
//   (`vt<(anonymous)::X>`, `VM::v<(anonymous)::X>`);
// - a lambda in a default argument of a member function declared in its
//   class takes the function's linkage even when it is defined out of line
//   (`_ZZN2DA1fEiEd_NKUlvE_clEv` is `linkonce_odr`), but a member function
//   template's specialization formed after the out-of-line definition has
//   an unnumbered, internal closure (`DM::f<int>`);
// - an instantiated default member initializer's lambda is numbered in
//   its class with no context declaration (`_ZNK2TCIiEUlvE_clEv`);
// - `internal_linkage` on a variable template partial specialization is
//   ignored (with a warning): `_Z3ilvIPiE` is `linkonce_odr`.
template <class T> int g(T t) { return t(); }
namespace { struct X {}; }

template <class T> struct TC {
  int m = g([] { return 1; });
  static int c;
};
template <class T> int TC<T>::c = g([] { return 2; });

template <class T> struct P {};
template <class T> struct P<T *> { static int c; };
template <class T> int P<T *>::c = g([] { return 3; });

template <class T> struct Out { struct In { static int c; }; };
template <class T> int Out<T>::In::c = g([] { return 4; });

template <class T> auto vt = [] { return 5; };
struct VM { template <class T> static inline auto v = [] { return 6; }; };

struct DA { static int f(int x = g([] { return 7; })); };
int DA::f(int x) { return x; }

struct DM { template <class T> static int f(int x = g([] { return 8; })); };
int before() { return DM::f<char>(); }
template <class T> int DM::f(int x) { return x; }

template <class T> int ilv = 9;
template <class T> __attribute__((internal_linkage)) int ilv<T *> = 10;

int use() {
  return TC<int>{}.m + TC<X>{}.m + TC<int>::c + TC<X>::c + P<int *>::c + Out<int>::In::c +
         g(vt<int>) + g(vt<X>) + g(VM::v<int>) + g(VM::v<X>) + DA::f() + DM::f<int>() +
         ilv<int> + ilv<int *>;
}
