// At clang compat 22 the trait in the template argument of nx is
// value-dependent until the expansion (WP-5832). The partial key
// records A::x and nx<true> and preserves the written argument of nx
// in the substituted root. The key still records one missed value
// (spec/sema-templates.md §4.10).
//@ std: c++20
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-function-args-over-pack-compat22.refs
template <class...> using V = void;
struct A { int x; };
template <int> struct I {};
template <class...> struct L {};
template <bool B> int nx() noexcept(B);
template <class, class> struct P {};
template <class... T> struct P<L<T...>, L<I<noexcept(nx<__is_same(V<decltype(T::x)>, void)>()) * 0 + sizeof(T)>...>> { static constexpr int v = 2; };
static_assert(P<L<A, A>, L<I<4>, I<4>>>::v == 2);
