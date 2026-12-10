// A failed constructor template deduction under an enclosing alias key: the
// qualified `::lib::id<...>::type` default template argument gives the alias
// the same delegation to a committed failed Deduction key as the unqualified
// `id<...>::type`, not an unaccounted miss (spec/ast.md §18.14.12,
// [temp.deduct.general]/8, WP-4979).
//@ std: c++17
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-enclosing.refs

template <bool B> struct bool_constant { static constexpr bool value = B; };
template <class T, class... A> using is_constructible_impl = bool_constant<__is_constructible(T, A...)>;
template <class T, class... A> struct is_constructible : is_constructible_impl<T, A...> {};

namespace lib {
template <class T> struct id { using type = T; };

struct RU {
  RU() {}
  template <class C, typename id<typename C::iterator>::type * = nullptr> RU(C &&) {}
};
struct AU {
  RU r;
  explicit AU(RU &&x) : r(static_cast<RU &&>(x)) {}
};
static_assert(is_constructible<AU, AU>::value, "");

struct RQ {
  RQ() {}
  template <class C, typename ::lib::id<typename C::iterator>::type * = nullptr> RQ(C &&) {}
};
struct AQ {
  RQ r;
  explicit AQ(RQ &&x) : r(static_cast<RQ &&>(x)) {}
};
static_assert(is_constructible<AQ, AQ>::value, "");
} // namespace lib
