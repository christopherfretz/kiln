// [temp.variadic], [temp.alias], [temp.deduct.general]: a pack expansion
// with known length zero forms no element and skips its pattern.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template <class...> using void_t = void;
template <class...> struct L {};
template <class, class> struct F2 {};
struct S { using X = int; };

template <class T, class Q, class = void> struct PA { static constexpr int v = 0; };
template <class T, class... Ts> struct PA<T, L<Ts...>, void_t<F2<typename T::X, Ts>...>> {
  static constexpr int v = 1;
};
template <class T, class Q, class = void> struct PB { static constexpr int v = 0; };
template <class T, class... Ts> struct PB<T, L<Ts...>, void_t<F2<Ts, typename T::X>...>> {
  static constexpr int v = 1;
};

static_assert(PA<int, L<>>::v == 1);
static_assert(PB<int, L<>>::v == 1);
static_assert(PA<S, L<short>>::v == 1 && PB<S, L<short>>::v == 1);
static_assert(PA<S, L<short, bool>>::v == 1 && PB<S, L<short, bool>>::v == 1);
static_assert(PA<int, L<short>>::v == 0 && PB<int, L<short>>::v == 0);
static_assert(PA<int, L<short, bool>>::v == 0 && PB<int, L<short, bool>>::v == 0);

template <class, class, class> struct F3 {};
template <class T, class A, class B, class = void> struct Both { static constexpr int v = 0; };
template <class T, class... A, class... B>
struct Both<T, L<A...>, L<B...>, void_t<F3<typename T::X, A, B>...>> {
  static constexpr int v = 1;
};
static_assert(Both<int, L<>, L<>>::v == 1);
static_assert(Both<S, L<>, L<>>::v == 1);
static_assert(Both<S, L<>, L<short>>::v == 0);
static_assert(Both<S, L<short>, L<>>::v == 0);
static_assert(Both<S, L<short>, L<bool>>::v == 1);
static_assert(Both<S, L<short>, L<bool, long>>::v == 0);
static_assert(Both<S, L<short, unsigned>, L<bool>>::v == 0);
static_assert(Both<int, L<short>, L<bool>>::v == 0);

template <class T, class... Ts>
auto left(T*, L<Ts...>) -> void_t<F2<typename T::X, Ts>...>;
int left(...);
template <class T, class... Ts>
auto right(T*, L<Ts...>) -> void_t<F2<Ts, typename T::X>...>;
int right(...);

static_assert(__is_same(decltype(left(static_cast<int*>(nullptr), L<>{})), void));
static_assert(__is_same(decltype(right(static_cast<int*>(nullptr), L<>{})), void));
static_assert(__is_same(decltype(left(static_cast<S*>(nullptr), L<short>{})), void));
static_assert(__is_same(decltype(right(static_cast<S*>(nullptr), L<short>{})), void));
static_assert(__is_same(decltype(left(static_cast<S*>(nullptr), L<short, bool>{})), void));
static_assert(__is_same(decltype(right(static_cast<S*>(nullptr), L<short, bool>{})), void));
static_assert(__is_same(decltype(left(static_cast<int*>(nullptr), L<short>{})), int));
static_assert(__is_same(decltype(right(static_cast<int*>(nullptr), L<short>{})), int));
static_assert(__is_same(decltype(left(static_cast<int*>(nullptr), L<short, bool>{})), int));
static_assert(__is_same(decltype(right(static_cast<int*>(nullptr), L<short, bool>{})), int));

template <class T, class... Ts> char left_param(T, L<Ts...>, F2<typename T::X, Ts>...);
int left_param(...);
template <class T, class... Ts> char right_param(T, L<Ts...>, F2<Ts, typename T::X>...);
int right_param(...);
static_assert(__is_same(decltype(left_param(0, L<>{})), char));
static_assert(__is_same(decltype(right_param(0, L<>{})), char));
static_assert(__is_same(decltype(left_param(S{}, L<bool>{}, F2<int, bool>{})), char));
static_assert(__is_same(decltype(right_param(S{}, L<bool>{}, F2<bool, int>{})), char));
static_assert(__is_same(decltype(left_param(0, L<bool>{}, F2<int, bool>{})), int));
static_assert(__is_same(decltype(right_param(0, L<bool>{}, F2<bool, int>{})), int));

// With T supplied explicitly, substitution checks its use in the trailing
// return type while Ts is still open for deduction.
template <class T, class... Ts>
auto left_explicit(L<Ts...>) -> void_t<F2<typename T::X, Ts>...>;
template <class> int left_explicit(...);
template <class T, class... Ts>
auto right_explicit(L<Ts...>) -> void_t<F2<Ts, typename T::X>...>;
template <class> int right_explicit(...);

static_assert(__is_same(decltype(left_explicit<int>(L<>{})), int));
static_assert(__is_same(decltype(right_explicit<int>(L<>{})), int));
static_assert(__is_same(decltype(left_explicit<S>(L<>{})), void));
static_assert(__is_same(decltype(right_explicit<S>(L<>{})), void));
static_assert(__is_same(decltype(left_explicit<S, short>(L<short, bool>{})), void));
static_assert(__is_same(decltype(right_explicit<S, short>(L<short, bool>{})), void));

template <class T, class... Ts> using LeftAlias = void_t<F2<typename T::X, Ts>...>;
template <class T, class... Ts> using RightAlias = void_t<F2<Ts, typename T::X>...>;
template <class T, class... Ts> using WrappedLeft = LeftAlias<T, Ts...>;
template <class T, class... Ts> using WrappedRight = RightAlias<T, Ts...>;

static_assert(__is_same(LeftAlias<int>, void) && __is_same(RightAlias<int>, void));
static_assert(__is_same(WrappedLeft<int>, void) && __is_same(WrappedRight<int>, void));
static_assert(__is_same(WrappedLeft<S, short>, void) && __is_same(WrappedRight<S, short>, void));
static_assert(__is_same(WrappedLeft<S, short, bool>, void) && __is_same(WrappedRight<S, short, bool>, void));

template <class T, class... Ts> concept LeftAliasOk = requires { typename LeftAlias<T, Ts...>; };
template <class T, class... Ts> concept RightAliasOk = requires { typename RightAlias<T, Ts...>; };
static_assert(LeftAliasOk<int> && RightAliasOk<int>);
static_assert(LeftAliasOk<S, short> && RightAliasOk<S, short>);
static_assert(LeftAliasOk<S, short, bool> && RightAliasOk<S, short, bool>);
static_assert(!LeftAliasOk<int, short> && !RightAliasOk<int, short>);
static_assert(!LeftAliasOk<int, short, bool> && !RightAliasOk<int, short, bool>);

// Namespace-qualified library templates and aliases carry the same pack
// operands as an unqualified specialization, including after a leading ::.
namespace lib {
template <class, class> struct Pair {};
template <class A, class B> using PairAlias = Pair<A, B>;
}
namespace lib_alias = lib;

template <int, class T, class Q, class = void> struct Qualified { static constexpr int v = 0; };
template <class T, class... Ts>
struct Qualified<0, T, L<Ts...>, void_t<lib::Pair<typename T::X, Ts>...>> {
  static constexpr int v = 1;
};
template <class T, class... Ts>
struct Qualified<1, T, L<Ts...>, void_t<lib::Pair<Ts, typename T::X>...>> {
  static constexpr int v = 1;
};
template <class T, class... Ts>
struct Qualified<2, T, L<Ts...>, void_t<::lib::Pair<typename T::X, Ts>...>> {
  static constexpr int v = 1;
};
template <class T, class... Ts>
struct Qualified<3, T, L<Ts...>, void_t<::lib::Pair<Ts, typename T::X>...>> {
  static constexpr int v = 1;
};
template <class T, class... Ts>
struct Qualified<4, T, L<Ts...>, void_t<lib_alias::PairAlias<typename T::X, Ts>...>> {
  static constexpr int v = 1;
};
template <class T, class... Ts>
struct Qualified<5, T, L<Ts...>, void_t<lib_alias::PairAlias<Ts, typename T::X>...>> {
  static constexpr int v = 1;
};

template <int K> constexpr bool qualified_cases =
    Qualified<K, int, L<>>::v == 1 && Qualified<K, S, L<>>::v == 1 &&
    Qualified<K, S, L<short, bool>>::v == 1 && Qualified<K, int, L<short, bool>>::v == 0;
static_assert(qualified_cases<0> && qualified_cases<1>);
static_assert(qualified_cases<2> && qualified_cases<3>);
static_assert(qualified_cases<4> && qualified_cases<5>);

// The same rule applies to a pack of unannotated base-specifiers.
template <class T, class... Ts> struct LeftBases : lib::Pair<typename T::X, Ts>... {};
template <class T, class... Ts> struct RightBases : lib_alias::Pair<Ts, typename T::X>... {};
static_assert(sizeof(LeftBases<int>) == 1 && sizeof(RightBases<int>) == 1);
static_assert(__is_base_of(lib::Pair<int, short>, LeftBases<S, short, bool>));
static_assert(__is_base_of(lib::Pair<bool, int>, RightBases<S, short, bool>));
