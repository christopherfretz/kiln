// [temp.arg.nontype]/1, [expr.context]/1: a braced template argument is a
// constant-expression, potentially evaluated also inside an unevaluated
// operand, so the static member it reads is instantiated with its
// initializer (WP-6030).
//@ expect: compile-ok
//@ std: c++20
template <int N> struct Num { static constexpr int value = N; };
template <class T, int N> concept Is = N == 7;
template <class T> struct Seven { static constexpr int value = 7; };
template <class T> struct Eight { static constexpr int value = 8; };

using Type = decltype(Num<{Seven<char>::value}>());
static_assert(Type::value == 7);
static_assert(sizeof(Num<{Seven<short>::value}>) == 1);
template <class T> constexpr bool simple = requires { Num<{Seven<int>::value}>(); };
static_assert(simple<int>);
// The argument of a return-type-requirement.
template <class T> constexpr bool fits = requires(T t) { { t } -> Is<{Seven<long>::value}>; };
template <class T> constexpr bool wrong = requires(T t) { { t } -> Is<{Eight<long>::value}>; };
static_assert(fits<int> && !wrong<int>);
