// The written-reference key of an alias use whose argument is a type trait
// over an unexpanded pack, at clang compat 19 (spec/sema-templates.md §4.10,
// WP-5845, WP-6382). In each `trait` function the trait is `true` for every
// element and is evaluated in the pattern, so the use has the key `<true, U>`
// there: it is one more place of the key of an ordinary use (`other` in `a`),
// and the lookup in the alias finds the member of `Co<true>` that each
// expansion finds. The ordinary use `<false, U>` in `plain` has its own key,
// whichever is declared first: `trait` comes first in `b` and second in the
// others. The lookup is a type in `Pa` and `Pb`, an expression in `Na`, and
// below another alias in `Fa`. `Po` has none, so its pattern has no key.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-settled-compat19.refs
template <class...> using V = void;
template <bool B> struct Co { using type = long; static constexpr int n = 8; };
template <> struct Co<false> { using type = char; static constexpr int n = 1; };
template <class X, class Y> struct Pair { X x; Y y; };
template <int N, class Y> struct Num { static constexpr int n = N; };
struct A { using x = int; };

namespace a {
template <bool B, class X> using Pa = Pair<typename Co<B>::type, X>;
template <class U> int plain(Pa<false, U> v);
template <class U, class... T> int trait(Pa<__is_same(V<decltype(sizeof(T))>, void), U>... v);
template <class U> int other(Pa<true, U> v);
int i = trait<short, A, A>({}, {}) + plain<short>({}) + other<short>({});
} // namespace a
namespace b {
template <bool B, class X> using Pb = Pair<typename Co<B>::type, X>;
template <class U, class... T> int trait(Pb<__is_same(V<decltype(sizeof(T))>, void), U>... v);
template <class U> int plain(Pb<false, U> v);
int i = trait<short, A, A>({}, {}) + plain<short>({});
} // namespace b
namespace n {
template <bool B, class X> using Na = Num<Co<B>::n, X>;
template <class U> int plain(Na<false, U> v);
template <class U, class... T> int trait(Na<__is_same(V<decltype(sizeof(T))>, void), U>... v);
int i = trait<short, A, A>({}, {}) + plain<short>({});
} // namespace n
namespace f {
template <class X, class Y> using Fst = X;
template <bool B, class X> using Fa = Fst<typename Co<B>::type, X>;
template <class U> int plain(Fa<false, U> v);
template <class U, class... T> int trait(Fa<__is_same(V<decltype(sizeof(T))>, void), U>... v);
int i = trait<short, A, A>({}, {}) + plain<short>({});
} // namespace f
namespace p {
template <bool B, class X> using Po = Pair<Co<B> *, X>;
template <class U> int plain(Po<false, U> v);
template <class U, class... T> int trait(Po<__is_same(V<decltype(sizeof(T))>, void), U>... v);
int i = trait<short, A, A>({}, {}) + plain<short>({});
} // namespace p
