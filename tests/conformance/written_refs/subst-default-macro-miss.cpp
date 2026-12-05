// WP-4470 ([temp.arg.general], [temp.spec.partial.match]): a type written
// through a macro in the default's lambda body has no pattern node, so the
// default's key counts a miss and the default retains its ordinary
// specialization miss. The enclosing partial match still reads
// unaccounted=0: it accounts for its own lookups and its link to the default.
//@ written-refs: subst-default-macro-miss.refs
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
