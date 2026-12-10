// spec/ast.md §18.14.12 "Places of the other key kinds" (WP-4981): a key of
// another kind than an attempt that closes in a home entered without a
// boundary while a collector of another home is open is `unswept:ambient`,
// never linked to that collector. Here the Satisfaction key of `traits<T *>`'s
// requires-clause closes in the unit home while matching `traits<char *>` for
// `__is_base_of` inside `primary<char *>`, checked for `impl`'s partial
// specialization under the alias `diff_t`.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-place-ambient-collector.refs

template <class T> constexpr bool is_obj = !__is_reference(T);
template <class I, class = void> struct base_traits {};
template <class I> struct traits : base_traits<I> {};
template <class T>
  requires is_obj<T>
struct traits<T *> {
  using diff = long;
};

template <class I>
concept primary = __is_base_of(base_traits<I, void>, traits<I>);
template <class I, class T> struct impl { using type = traits<I>; };
template <class I, class T>
  requires primary<I>
struct impl<I, T> { using type = T; };

template <class I> struct inc { using diff = int; };
template <class I> using diff_t = typename impl<I, inc<I>>::type::diff;
using D = diff_t<char *>;
