// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: where no key records the
// substitution (the declared type of a member, a function body), each name of
// the operand a nested requirement skips has a miss for the specialization in
// place of a row (WP-5771).
//@ std: c++20
//@ written-refs: nested-requirement-skipped-operand-member.refs

struct X { };
template <bool> struct B { };
template <class T> struct K { static constexpr int n = 1; using type = int; };
template <class T> concept Yes = sizeof(T) > 0;
template <class T> concept No = sizeof(T) == 99;

template <class T> struct M {
  using Or = B<requires { requires Yes<T> || (sizeof(typename K<T>::type) > 0); }>;
  B<requires { requires No<T> && (K<T>::n > 0); }> field;
  void param(B<requires { requires Yes<T> || (K<T>::n > 0); }>);
  // Evaluated: rows, no miss.
  using Both = B<requires { requires Yes<T> && (sizeof(typename K<T>::type) > 0); }>;
};
template struct M<X>;

template <class T> constexpr bool body() {
  return requires { requires Yes<T> || K<T>::n > 0; };
}
static_assert(body<X>());
