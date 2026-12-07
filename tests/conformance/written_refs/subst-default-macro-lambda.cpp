// WP-4470, WP-4477 ([temp.arg.general], [temp.spec.partial.match]): a type
// written through a macro in a default template argument's lambda body is now
// located in expansion order, so the default's key accounts for all 3 rows
// with unaccounted=0 and zero spec-misses.
//@ written-refs: subst-default-macro-lambda.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
#define TX typename T::X
template<class...> using void_t = void;
struct S { struct X { int m; }; };
template<class T, class D = void_t<decltype([] { TX p{}; return p.m; }())>>
struct R { using d = D; };
template<class T, class = void> struct P { static constexpr int v = 0; };
template<class T> struct P<T, typename R<T>::d> { static constexpr int v = 1; };
int r = P<S>::v;
static_assert(P<S>::v == 1);
