// spec/sema-templates.md §4.10: at clang compat 22 substitution rebuilds a
// reference to a function template specialization without its written
// arguments, as before WP-5845: the root of the partial specialization's key
// names `nx()`. Below 22 the reference keeps arguments that hold a pack,
// because an alias argument there is substituted by its value.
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
