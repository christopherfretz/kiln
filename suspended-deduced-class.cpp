template <int N> struct S { char c[N]; using next = S<N + 1>; };
struct R1 { char c[10]; }; struct R2 { char c[20]; };
template <class... L> struct Over : L... { using L::operator()...; };
template <class... L> Over(L...) -> Over<L...>;
template <class P> concept Two = sizeof(P) == 2;
template <int N, int M> concept Same = N == M;
template <bool B> struct Bool { static constexpr bool value = B; };
template <class T> using a = Bool<noexcept([]<class X>(X) noexcept(noexcept(Over{[](auto q) noexcept {}}(X()))) {}(T()))>; static_assert(a<S<2>>::value);
