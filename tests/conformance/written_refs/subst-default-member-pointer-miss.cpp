// WP-4470 ([temp.arg.general], [temp.spec.partial.match]): the default
// misses its member-pointer qualifier and retains its specialization miss.
//@ written-refs: subst-default-member-pointer-miss.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
template<class...> using void_t = void;
struct B { using X = int; };
struct S : B { struct X { int m; }; };
template<class T, class D = void_t<int T::X::*>> struct R { using d = D; };
template<class T, class = void> struct P { static constexpr int v = 0; };
template<class T> struct P<T, typename R<T>::d> { static constexpr int v = 1; };
int r = P<S>::v;
static_assert(P<S>::v == 1);
