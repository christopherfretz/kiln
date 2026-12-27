// spec/sema-templates.md §4.10: at clang compat 22 the trait remains
// dependent in the pattern (WP-5832). In the partial specialization the
// written argument of nx names A::x after substitution. The two elements
// select nx<true> and share the same key. The root retains the substituted
// expression inside noexcept.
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
