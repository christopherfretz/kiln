// [expr.const]/21-22, [class.default.ctor]/5, [expr.prim.lambda.closure]/11:
// a defaulted special member and the conversion of a closure to a function
// pointer that a braced-init-list needs are defined, in a template
// definition too; a function that is not constexpr or whose call is the
// operand's own is not instantiated (WP-5599).
//@ expect: compile-ok
//@ std: c++20
struct Df { int x = 5; constexpr Df() = default; };
decltype(char{Df{}.x}) *p1;
struct Dg { int x = 5; constexpr Dg() = default; };
template <class Z> int un() { return sizeof(char{Dg{}.x}); }
constexpr int cl(int (*p)()) { return p(); }
constexpr auto L = [](auto... a) -> int { return 5; };
int n2 = sizeof(char{cl(L)});
// [dcl.type.decltype]/2: the list's element is not the operand itself, so
// its temporary has a destructor, which is not constexpr.
template <int N> struct DN { int x = 1; ~DN() { static_assert(N < 0); } };
template <int N> DN<N> dn();
decltype(DN<1>{dn<1>()}) *p3;
struct Q { template <class T> friend bool operator==(const Q &, const T &) { static_assert(sizeof(T) == 99); return true; } };
template <class T> struct Cmp { T t; bool operator==(const Cmp &) const = default; };
decltype(int{Cmp<Q>{} == Cmp<Q>{}}) *p4;
// `&M::m<int>` names `m<int, char>` once its target type is known: the
// specialization it names without one is not instantiated.
struct M { template <class T, class U = int> constexpr U m() { static_assert(sizeof(U) != 4); return U(); } };
constexpr int fx(char (M::*)()) { return 1; }
decltype(int{fx(&M::m<int>)}) *p6;
