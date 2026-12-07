// Concrete substitution keys are not pure under point-of-use ADL or type
// completion (WP-4665, spec/ast.md §18.14.1, §18.14.3): repeating DefaultArg,
// NttpType, or Alias with the same canonical arguments after a better ADL
// overload (or completing a forward-declared type) marks the committed key
// `diverged` and marks uncovered ordinary bindings.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: concrete-adl-divergence.refs

namespace n {
struct List {};
int f(...);
short g(List);
}
template<class, class> struct Pair {};
template<class L, class D = Pair<decltype(f(L{})), decltype(g(L{}))>>
struct Sel { using type = D; };
template<class L, decltype(f(L{})) V = 0>
struct Nt { static constexpr auto value = V; };
template<class L> using Al = decltype(f(L{}));

using L1 = n::List;
using S1 = Sel<n::List>::type;
using N1 = decltype(Nt<n::List>::value);
using A1 = Al<n::List>;

namespace n {
char f(List);
}

using S2 = Sel<n::List>::type;
using N2 = decltype(Nt<n::List>::value);
using A2 = Al<L1>;

struct Incomplete;
template<class T> struct Tag { using type = T; };
template<class T, bool B = (sizeof(typename Tag<T>::type*) > 0) && requires { sizeof(T); }>
struct HasSize { static constexpr bool value = B; };
static_assert(!HasSize<Incomplete>::value);
struct Incomplete {};
static_assert(HasSize<Incomplete>::value);
