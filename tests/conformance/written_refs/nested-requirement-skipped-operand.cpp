// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: the operand a nested
// requirement skips has no row for the substitution, and the key counts its
// names as skipped, as for the same clause outside a nested requirement
// (WP-5771).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: nested-requirement-skipped-operand.refs

struct X { };
template <class T> struct G { static constexpr int n = 1; };
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = sizeof(T) > 0;

template <class T> concept direct_and = No<T> && G<T>::n > 0;
template <class T> concept direct_or = Yes<T> || G<T>::n > 0;
template <class T> concept nested_and = requires { requires No<T> && G<T>::n > 0; };
template <class T> concept nested_or = requires { requires Yes<T> || G<T>::n > 0; };
template <class T> concept local_or = requires(T t) { requires Yes<decltype(t)> || G<T>::n > 0; };
// Evaluated: rows, and nothing skipped.
template <class T> concept nested_both = requires { requires Yes<T> && G<T>::n > 0; };
// The skipped operand is not dependent: its names have rows in the pattern.
template <class T> concept nested_fixed = requires { requires true || G<int>::n > 0; };
static_assert(!direct_and<X> && direct_or<X>);
static_assert(!nested_and<X> && nested_or<X> && local_or<X> && nested_both<X> && nested_fixed<X>);

template <class T> constexpr bool in_function() {
  return requires { requires Yes<T> || G<T>::n > 0; };
}
static_assert(in_function<X>());
