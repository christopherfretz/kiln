// [temp.alias]/3, [temp.variadic]/11 (WP-5256). A resolved variable
// template-id still expands packs named by its written argument.
//@ std: c++20

template <class> using Discard = int;
template <class...> using void_t = void;
template <class> constexpr bool value = true;
template <bool> struct Select {};
struct HasType { using member = int; };
struct OtherType { using member = long; };
struct NoType {};

// Each element selects vi<int>, but each contributes to the fold.
template <class> constexpr int vi = 0;
template <> constexpr int vi<int> = 7;
template <class... Ts> constexpr int sum() {
  return (vi<Discard<Ts>> + ... + 0);
}
static_assert(sum<char, long, short>() == 21);

// The first fold expands the two packs together. In the second, Us
// expands inside the written argument, independently of the Ts fold.
template <class... Ts> struct Outer {
  template <class... Us>
  static constexpr int zip(int, Select<(value<void_t<typename Ts::member,
                                                    typename Us::member>> && ...)>* = nullptr) {
    return 1;
  }
  template <class... Us> static constexpr int zip(...) { return 2; }

  template <class... Us>
  static constexpr int nested(int, Select<(value<void_t<typename Ts::member,
                                                       typename Us::member...>> && ...)>* = nullptr) {
    return 1;
  }
  template <class... Us> static constexpr int nested(...) { return 2; }
};

using Pair = Outer<HasType, OtherType>;
static_assert(Pair::zip<OtherType, HasType>(0) == 1);
static_assert(Pair::zip<OtherType, NoType>(0) == 2);
static_assert(Pair::nested<HasType>(0) == 1);
static_assert(Pair::nested<HasType, OtherType, HasType>(0) == 1);
static_assert(Pair::nested<HasType, NoType, OtherType>(0) == 2);

template <template <class> class> using DiscardT = int;
template <class> struct A {};
template <class> struct B {};
template <template <class> class... TTs> constexpr bool fold_templates() {
  return (value<DiscardT<TTs>> && ...);
}
static_assert(fold_templates<A, B>());

template <decltype(sizeof(0))> using DiscardN = int;
template <class... Ts> constexpr bool fold_sizes() {
  return (value<DiscardN<sizeof(typename Ts::member)>> && ...);
}
static_assert(fold_sizes<HasType, OtherType>());
