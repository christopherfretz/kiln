// WP-4470 ([temp.arg.general], [temp.spec.partial.match]): a default's keyed
// miss does not replace its ordinary specialization miss. The miss comes from
// a repeated dependent type in a requires-expression parameter inside the
// default's lambda body (unscoped with two occurrences in the same template);
// the enclosing partial match, which fills that default, is charged (WP-5085).
//@ written-refs: subst-default-requires-param-miss.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template<class...> using void_t = void;
struct S { struct X { int m; }; };
template<class T, class D = void_t<decltype([] { return requires(typename T::X p) { p.m; }; }())>>
struct R { using d = D; typename T::X other; };
template<class T, class = void> struct P { static constexpr int v = 0; };
template<class T> struct P<T, typename R<T>::d> { static constexpr int v = 1; };
int r = P<S>::v;
static_assert(P<S>::v == 1);
