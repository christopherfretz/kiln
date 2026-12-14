// [temp.alias]/3, [temp.variadic]/11 (WP-5256). The written argument of a
// resolved variable template-id can name a pack that its canonical argument
// has discarded. A fold still substitutes the written argument for every
// element of that pack.
//@ std: c++20

template <class> using Discard = int;
template <class...> using void_t = void;
template <class> constexpr bool value = true;
template <bool> struct Select {};
struct HasType { using member = int; };
struct OtherType { using member = long; };
struct NoType {};

template <template <class...> class TT> void explicit_lambda() {
  []<class... Us>(Select<(value<TT<typename Us::member>> && ...)>* = nullptr) {}
      .template operator()<HasType, OtherType>();
}
template void explicit_lambda<Discard>();

template <template <class...> class TT> constexpr bool generic_lambda() {
  return [](auto... xs) {
    return (value<TT<typename decltype(xs)::member>> && ...);
  }(HasType{}, OtherType{});
}
static_assert(generic_lambda<Discard>());

template <class... Ts>
constexpr int f(Select<(value<void_t<typename Ts::member>> && ...)>* = nullptr) {
  return 1;
}
static_assert(f<HasType, OtherType>() == 1);

template <class... Ts>
constexpr int check(int, Select<(value<void_t<typename Ts::member>> || ...)>* = nullptr) {
  return 1;
}
template <class... Ts> constexpr int check(...) { return 2; }

static_assert(check<>(0, static_cast<Select<false>*>(nullptr)) == 1);
static_assert(check<HasType>(0, static_cast<Select<true>*>(nullptr)) == 1);
static_assert(check<HasType, OtherType>(0, static_cast<Select<true>*>(nullptr)) == 1);
static_assert(check<HasType, NoType>(0) == 2);
static_assert(check<NoType, HasType>(0) == 2);
