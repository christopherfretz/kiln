// The value of an instantiation-dependent alias argument names a class whose
// `type` is private (spec/ast.md §18.14, WP-5845): the substitution of the
// value fails, so the use keeps its arguments as written and the deduction
// of `f` reaches `typename Pv<true, long>::type`, not `long`.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-private-compat19.refs
template <class...> using V = void;
struct A { int x; };
template <bool B, class T> class Pv { using type = T; };
template <bool B, class T> using Pa = typename Pv<B, T>::type;
template <class T> Pa<sizeof(V<decltype(T::x)> *) != 0, long> f(T *);
template <class T> char f(...);
static_assert(sizeof(f<A>(nullptr)) == 1);
