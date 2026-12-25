// spec/sema-templates.md §4.10: at clang compat 19 substitution keeps the
// written arguments of a rebuilt function reference only while they hold an
// unexpanded pack. Here they hold none, so the root of the partial
// specialization's key names `nx()`, as at 22 and before WP-5845.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-function-args-no-pack-compat19.refs
template <class...> using V = void;
struct A { int x; };
template <int> struct I {};
template <class...> struct L {};
template <bool B> int nx() noexcept(B);
template <class, class> struct P {};
template <class T> struct P<L<T>, L<I<noexcept(nx<__is_same(V<decltype(T::x)>, void)>()) * 0 + sizeof(T)>>> { static constexpr int v = 2; };
static_assert(P<L<A>, L<I<4>>>::v == 2);
