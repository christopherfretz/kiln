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
// - (a default argument's closure: lambda_linkage_default_arg_owner.cpp,
//   lambda_default_arg_member_template_out_of_line.cpp);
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

template <class T> int ilv = 9;
template <class T> __attribute__((internal_linkage)) int ilv<T *> = 10;

int use() {
  return TC<int>{}.m + TC<X>{}.m + TC<int>::c + TC<X>::c + P<int *>::c + Out<int>::In::c +
         g(vt<int>) + g(vt<X>) + g(VM::v<int>) + g(VM::v<X>) +
         ilv<int> + ilv<int *>;
}
