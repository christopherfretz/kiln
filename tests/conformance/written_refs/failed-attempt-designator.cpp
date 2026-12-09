// A dependent field designator that fails in SFINAE (a non-aggregate, or an
// aggregate without the field) records an unresolved designator row in the
// failed attempt's key, so the Deduction and PartialMatch attempts commit
// Failed keys instead of being dropped (spec/ast.md §18.14.12,
// [dcl.init.aggr]/3.1, [temp.deduct.general]/8, WP-4979).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-designator.refs

template <class...> using void_t = void;
struct Agg { int a; };
struct Other { int b; };

template <class T> auto f(T) -> decltype(T{.a = 1}, 1) { return 1; }
int f(...);
int use_f() { return f(1) + f(Other{}) + f(Agg{}); }

template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, void_t<decltype(T{.a = 1})>> { static constexpr int v = 1; };
static_assert(P<Agg>::v == 1);
static_assert(P<int>::v == 0);
static_assert(P<Other>::v == 0);
