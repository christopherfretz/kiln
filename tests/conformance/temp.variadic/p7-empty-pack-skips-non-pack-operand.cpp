// [temp.variadic]/7 (WP-4387): an empty pack expansion expands to zero
// elements without substituting non-pack operands of its pattern, regardless
// of operand order and across function types, decltype/expression patterns,
// arrays, pointers-to-members, NTTP packs, sizeof(Ts), folds, base lists,
// mem-initializers, using-declarations, function parameter packs, and
// template template parameter packs.
//@ expect: compile-ok
//@ oracle: gcc
//@ std: c++20

template <class...> struct L {};
template <class...> using void_t = void;
template <class, class> struct F2 {};
template <class, class, class> struct F3 {};
template <auto> struct I {};
template <int...> struct IL {};
template <class T> T declval();

struct Good {
  using X = int;
  static constexpr int k = 7;
};

// 1. Core shape: function type pattern (both operand orders).
template <class T, class Q, class = void> struct S1A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S1A<T, L<Ts...>, void_t<void(typename T::X, Ts)...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct S1B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S1B<T, L<Ts...>, void_t<void(Ts, typename T::X)...>> { static constexpr int v = 1; };

static_assert(S1A<int, L<>>::v == 1);
static_assert(S1B<int, L<>>::v == 1);
static_assert(S1A<int, L<int>>::v == 0);
static_assert(S1B<int, L<int>>::v == 0);
static_assert(S1A<Good, L<int>>::v == 1);
static_assert(S1B<Good, L<int>>::v == 1);

// 2. decltype(F2<...>()): both operand orders.
template <class T, class Q, class = void> struct S2A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S2A<T, L<Ts...>, void_t<decltype(F2<typename T::X, Ts>())...>> {
  static constexpr int v = 1;
};

template <class T, class Q, class = void> struct S2B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S2B<T, L<Ts...>, void_t<decltype(F2<Ts, typename T::X>())...>> {
  static constexpr int v = 1;
};

static_assert(S2A<int, L<>>::v == 1);
static_assert(S2B<int, L<>>::v == 1);
static_assert(S2A<int, L<int>>::v == 0);
static_assert(S2B<int, L<int>>::v == 0);

// 3. decltype(declval<typename T::X>() + declval<Ts>()): both operand orders.
template <class T, class Q, class = void> struct S3A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S3A<T, L<Ts...>, void_t<decltype(declval<typename T::X>() + declval<Ts>())...>> {
  static constexpr int v = 1;
};

template <class T, class Q, class = void> struct S3B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S3B<T, L<Ts...>, void_t<decltype(declval<Ts>() + declval<typename T::X>())...>> {
  static constexpr int v = 1;
};

static_assert(S3A<int, L<>>::v == 1);
static_assert(S3B<int, L<>>::v == 1);
static_assert(S3A<int, L<int>>::v == 0);
static_assert(S3B<int, L<int>>::v == 0);
static_assert(S3A<Good, L<int>>::v == 1);
static_assert(S3B<Good, L<int>>::v == 1);

// 4. Array of specialization F2<...>[2]: both operand orders.
template <class T, class Q, class = void> struct S4A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S4A<T, L<Ts...>, void_t<F2<typename T::X, Ts>[2]...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct S4B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S4B<T, L<Ts...>, void_t<F2<Ts, typename T::X>[2]...>> { static constexpr int v = 1; };

static_assert(S4A<int, L<>>::v == 1);
static_assert(S4B<int, L<>>::v == 1);
static_assert(S4A<int, L<int>>::v == 0);
static_assert(S4B<int, L<int>>::v == 0);

// 5. Pointer-to-member F2<int T::X::*, Ts>: both operand orders.
template <class T, class Q, class = void> struct S5A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S5A<T, L<Ts...>, void_t<F2<int T::X::*, Ts>...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct S5B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S5B<T, L<Ts...>, void_t<F2<Ts, int T::X::*>...>> { static constexpr int v = 1; };

static_assert(S5A<int, L<>>::v == 1);
static_assert(S5B<int, L<>>::v == 1);
static_assert(S5A<int, L<int>>::v == 0);
static_assert(S5B<int, L<int>>::v == 0);

// 6. Non-type dependent arg before pack F3<I<T::k>, Ts, int>: both orders.
template <class T, class Q, class = void> struct S6A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S6A<T, L<Ts...>, void_t<F3<I<T::k>, Ts, int>...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct S6B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S6B<T, L<Ts...>, void_t<F3<Ts, I<T::k>, int>...>> { static constexpr int v = 1; };

static_assert(S6A<int, L<>>::v == 1);
static_assert(S6B<int, L<>>::v == 1);
static_assert(S6A<int, L<int>>::v == 0);
static_assert(S6B<int, L<int>>::v == 0);
static_assert(S6A<Good, L<int>>::v == 1);
static_assert(S6B<Good, L<int>>::v == 1);

// 7. NTTP pack F2<typename T::X, I<Ns>>: both operand orders.
template <class T, class Q, class = void> struct S7A { static constexpr int v = 0; };
template <class T, int... Ns>
struct S7A<T, IL<Ns...>, void_t<F2<typename T::X, I<Ns>>...>> { static constexpr int v = 1; };

template <class T, class Q, class = void> struct S7B { static constexpr int v = 0; };
template <class T, int... Ns>
struct S7B<T, IL<Ns...>, void_t<F2<I<Ns>, typename T::X>...>> { static constexpr int v = 1; };

static_assert(S7A<int, IL<>>::v == 1);
static_assert(S7B<int, IL<>>::v == 1);
static_assert(S7A<int, IL<1>>::v == 0);
static_assert(S7B<int, IL<1>>::v == 0);
static_assert(S7A<Good, IL<1>>::v == 1);
static_assert(S7B<Good, IL<1>>::v == 1);

// 8. I<sizeof(Ts)>: both operand orders.
template <class T, class Q, class = void> struct S8A { static constexpr int v = 0; };
template <class T, class... Ts>
struct S8A<T, L<Ts...>, void_t<F2<typename T::X, I<sizeof(Ts)>>...>> {
  static constexpr int v = 1;
};

template <class T, class Q, class = void> struct S8B { static constexpr int v = 0; };
template <class T, class... Ts>
struct S8B<T, L<Ts...>, void_t<F2<I<sizeof(Ts)>, typename T::X>...>> {
  static constexpr int v = 1;
};

static_assert(S8A<int, L<>>::v == 1);
static_assert(S8B<int, L<>>::v == 1);
static_assert(S8A<int, L<int>>::v == 0);
static_assert(S8B<int, L<int>>::v == 0);

// 9. Folds over empty packs (both operand orders, binary and unary).
template <class T, class... Ts>
constexpr int fold_a() {
  return (0 + ... + sizeof(F2<typename T::X, Ts>));
}
template <class T, class... Ts>
constexpr int fold_b() {
  return (0 + ... + sizeof(F2<Ts, typename T::X>));
}
template <class T, class... Ts>
constexpr bool fold_unary_a() {
  return (... && (sizeof(F2<typename T::X, Ts>) > 0));
}
template <class T, class... Ts>
constexpr bool fold_unary_b() {
  return (... && (sizeof(F2<Ts, typename T::X>) > 0));
}
static_assert(fold_a<int>() == 0);
static_assert(fold_b<int>() == 0);
static_assert(fold_unary_a<int>());
static_assert(fold_unary_b<int>());

// 10. Base lists and mem-initializers (both operand orders).
template <class T, class... Ts>
struct BaseA : F2<typename T::X, Ts>... {
  BaseA() : F2<typename T::X, Ts>()... {}
};
template <class T, class... Ts>
struct BaseB : F2<Ts, typename T::X>... {
  BaseB() : F2<Ts, typename T::X>()... {}
};
BaseA<int> ba;
BaseB<int> bb;

// 11. Alias / template argument list with sizeof(F2<...>) (both orders).
template <class T, class... Ts>
using U9A = L<I<sizeof(F2<typename T::X, Ts>)>...>;
template <class T, class... Ts>
using U9B = L<I<sizeof(F2<Ts, typename T::X>)>...>;
U9A<int> u9a;
U9B<int> u9b;

// 12. Using-declarator pack (both operand orders).
template <class T, class... Ts>
struct UsingA : F2<typename T::X, Ts>... {
  using F2<typename T::X, Ts>::foo...;
};
template <class T, class... Ts>
struct UsingB : F2<Ts, typename T::X>... {
  using F2<Ts, typename T::X>::foo...;
};
UsingA<int> ua;
UsingB<int> ub;

// 13. Empty function parameter pack (both operand orders).
template <class T, class... Ts>
constexpr int fn_pack_a(Ts... ts) {
  int a[] = {0, ((void)sizeof(typename T::X), (void)ts, 1)...};
  return a[0];
}
template <class T, class... Ts>
constexpr int fn_pack_b(Ts... ts) {
  int a[] = {0, ((void)ts, (void)sizeof(typename T::X), 1)...};
  return a[0];
}
static_assert(fn_pack_a<int>() == 0);
static_assert(fn_pack_b<int>() == 0);

// 14. Empty template template parameter pack.
template <class T, template <class> class... TTs>
struct TtpEmpty {
  using U = L<TTs<typename T::X>...>;
};
TtpEmpty<int> ttp_empty;

// 15. Negative checks: nested expansion and sizeof...(Ts) do not make an
// outer non-empty expansion look empty, and a length mismatch still fails
// SFINAE even with an invalid non-pack operand before both packs.
template <class T, class A, class B, class = void> struct Nested { static constexpr int v = 0; };
template <class T, class... Ts, class... Us>
struct Nested<T, L<Ts...>, L<Us...>, void_t<F2<L<Ts...>, F2<typename T::X, Us>>...>> {
  static constexpr int v = 1;
};
static_assert(Nested<int, L<>, L<int>>::v == 0);
static_assert(Nested<int, L<int>, L<>>::v == 1);

template <class T, class A, class B, class = void> struct Sop { static constexpr int v = 0; };
template <class T, class... Ts, class... Us>
struct Sop<T, L<Ts...>, L<Us...>, void_t<F3<I<sizeof...(Ts)>, typename T::X, Us>...>> {
  static constexpr int v = 1;
};
static_assert(Sop<int, L<>, L<int>>::v == 0);
static_assert(Sop<int, L<int>, L<>>::v == 1);

template <class T, class A, class B, class = void> struct Mismatch { static constexpr int v = 0; };
template <class T, class... Ts, class... Us>
struct Mismatch<T, L<Ts...>, L<Us...>, void_t<void(typename T::X, Ts, Us)...>> {
  static constexpr int v = 1;
};
static_assert(Mismatch<int, L<>, L<int>>::v == 0);
static_assert(Mismatch<int, L<int>, L<>>::v == 0);
static_assert(Mismatch<int, L<>, L<>>::v == 1);
