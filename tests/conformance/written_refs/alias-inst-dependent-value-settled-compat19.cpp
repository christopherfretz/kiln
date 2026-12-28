// A use of an alias template that keeps its arguments as written has no
// written-reference key at clang compat 19 (spec/sema-templates.md §4.10,
// WP-5845). In each `trait` function the first argument is a type trait over
// an unexpanded pack: its converted form is the placeholder `false`, and
// every element is `true`. The other argument is dependent, and the lookup in
// the alias needs only the first one, so the ordinary use `<false, U>` in
// `plain` has a key for the pattern. The use in `trait` is no place of that
// key and leaves it certified, whichever is declared first: `trait` comes
// first in `b` and second in the others. The lookup is a type in `Pa` and
// `Pb`, an expression in `Na`, and below another alias in `Fa`. `Po` has none,
// so its pattern has no key.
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
