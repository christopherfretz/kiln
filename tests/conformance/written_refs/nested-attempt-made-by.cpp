// The records a failed outer attempt makes inside its own substitution are
// linked to it (spec/ast.md §18.14.12, WP-5087).
//
// `h(3)` tries the template `h<int>` before it picks `h(int)`: the deduction
// fails in its return type, after substituting the alias `is_detected`
// (whose partial-specialization match of `detector` substitutes `has_f_t`)
// and `enable_if_t<false, int>`. Each nested key is placed at the key that
// substituted it (`place=subst:<header>`), so the chain
// `has_f_t<int> -> detector match -> is_detected -> deduce h<int>` ends at
// the call (`place=written:expr`). The alias templates' own rows, keyed by
// the template with no arguments (§18.9.2), name the keys whose run made
// them (`made=`).
//
// `k(4)` succeeds and substitutes the same `is_detected<has_f_t, int>`: that
// key is one record with two places, the failed `h` deduction and the call
// of `k` (a successful deduction has no key).
//
// Compat 19: at 22, `h(int)` is a perfect match and the template candidate
// is not deduced.

//@ std: c++20
//@ args: -fclang-compat=19 -fkiln-written-ref-keys
//@ written-refs: nested-attempt-made-by.refs

namespace s {
template <class T, T v> struct constant { static constexpr T value = v; };
template <class...> using void_t = void;
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T> T &&declval();
}

namespace lib {
template <class, template <class...> class Op, class... Args> struct detector {
  using value_t = s::constant<bool, false>;
};
template <template <class...> class Op, class... Args>
struct detector<s::void_t<Op<Args...>>, Op, Args...> {
  using value_t = s::constant<bool, true>;
};
template <template <class...> class Op, class... Args>
using is_detected = typename detector<void, Op, Args...>::value_t;
template <class T> using has_f_t = decltype(s::declval<T>().f());

template <class T> s::enable_if_t<is_detected<has_f_t, T>::value, int> h(const T &) { return 1; }
template <class T> s::enable_if_t<!is_detected<has_f_t, T>::value, int> k(const T &) { return 3; }
inline int h(int) { return 2; }
inline int use() { return h(3) + k(4); }
}

int main() { return lib::use() == 5 ? 0 : 1; }
