// An empty expansion has no lookup for T::X. Nonempty expansions keep
// the written X occurrence for each successful partial-match key.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-empty-pack.refs

template <class...> using void_t = void;
template <class...> struct L {};
template <class, class> struct F2 {};
template <class T, class Q, class = void> struct PA { static constexpr int v = 0; };
template <class T, class... Ts> struct PA<T, L<Ts...>, void_t<F2<typename T::X, Ts>...>> { static constexpr int v = 1; };
template <class T, class Q, class = void> struct PB { static constexpr int v = 0; };
template <class T, class... Ts> struct PB<T, L<Ts...>, void_t<F2<Ts, typename T::X>...>> { static constexpr int v = 1; };
struct S { using X = int; };
static_assert(PA<int, L<>>::v == 1);
static_assert(PB<int, L<>>::v == 1);
static_assert(PA<S, L<>>::v == 1);
static_assert(PB<S, L<>>::v == 1);
static_assert(PA<S, L<short>>::v == 1);
static_assert(PB<S, L<short>>::v == 1);
static_assert(PA<S, L<char, long>>::v == 1);
static_assert(PB<S, L<char, long>>::v == 1);

// The ordinary occurrence after a skipped pattern still gets its row.
template <class T, class Q, class = void> struct Tail { static constexpr int v = 0; };
template <class T, class... Ts> struct Tail<T, L<Ts...>, void_t<F2<typename T::X, Ts>..., typename T::X>> { static constexpr int v = 1; };
static_assert(Tail<S, L<>>::v == 1);
static_assert(Tail<S, L<short>>::v == 1);

// A qualifier and terminal in T::X::Y are also skipped with the pattern.
template <class, class, class> struct F3 {};
struct Nested { struct X { using Y = int; }; };
template <class T, class Q, class = void> struct DeepA { static constexpr int v = 0; };
template <class T, class... Ts> struct DeepA<T, L<Ts...>, void_t<F3<typename T::X::Y, typename T::X, Ts>...>> { static constexpr int v = 1; };
template <class T, class Q, class = void> struct DeepB { static constexpr int v = 0; };
template <class T, class... Ts> struct DeepB<T, L<Ts...>, void_t<F3<Ts, typename T::X, typename T::X::Y>...>> { static constexpr int v = 1; };
static_assert(DeepA<int, L<>>::v == 1);
static_assert(DeepB<int, L<>>::v == 1);
static_assert(DeepA<S, L<>>::v == 1);
static_assert(DeepB<S, L<>>::v == 1);
static_assert(DeepA<Nested, L<short>>::v == 1);
static_assert(DeepB<Nested, L<short>>::v == 1);
