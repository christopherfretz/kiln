// WP-4981: alias and default-argument keys substituted while a class
// template's definition is replayed (a base clause, a member alias, a base's
// default template argument) carry `PLACE_INCOMPLETE` `class-definition`; the
// failed constructor deduction they delegate to keeps its mem-initializer,
// alias and type-query places, and the alias keys nested in them are placed at
// the enclosing alias or default-argument key. Pinned to `-fclang-compat=22`:
// at 19, `lib::R`'s constructor template is also deduced for `R`'s copy and
// move, which adds attempt keys this test is not about.
//@ std: c++17
//@ args: -fkiln-written-ref-keys -fclang-compat=22
//@ written-refs: subst-place-class-definition.refs

namespace mini {
template <bool B> struct bool_constant { static constexpr bool value = B; };
template <bool B> using bool_c = bool_constant<B>;
template <class T, class... A>
using is_constructible_impl = bool_c<__is_constructible(T, A...)>;
template <class T, class... A>
struct is_constructible : is_constructible_impl<T, A...> {};
template <bool, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T, class = is_constructible_impl<T>> struct base {};
template <class T> struct holder : base<T> {
  using constructible = is_constructible_impl<T, T>;
  T v;
  template <class U, class = enable_if_t<is_constructible<T, U>::value>>
  explicit holder(U &&u) : v(static_cast<U &&>(u)) {}
};
} // namespace mini
namespace lib {
struct R {
  R() {}
  template <class C, class = typename C::iterator> R(C &&) {}
};
struct P {
  R r;
  explicit P(R &&x) : r(static_cast<R &&>(x)) {}
};
} // namespace lib
namespace legacy {
int use() {
  mini::holder<lib::P> h((lib::P(lib::R())));
  return mini::holder<lib::P>::constructible::value ? 0 : 1;
}
} // namespace legacy
