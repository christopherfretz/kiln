// [temp.inst]/8, [expr.const]/21: every construct that is instantiated
// from inside an unevaluated operand is an evaluation context of its own.
// The value `cv<N>` it reads is needed and instantiated there although
// `decltype` encloses the use, and `sizeof(bv<N>)` in it needs only the
// declaration: each `bv<N>` fails if its initializer is instantiated
// (WP-5599).
//@ expect: compile-ok
//@ std: c++20
template <int N> struct B { static_assert(N < 0); static constexpr int v = 5; };
template <int N> constexpr int bv = B<N>::v;
template <int N> constexpr int cv = N;
template <int N, int V> struct Is { static_assert(N == V); };
#define USE(n) (cv<n> + int(sizeof(bv<n>)) * 0)
#define NEEDS(n) Is<cv<n> + int(sizeof(bv<n>)) * 0, n>()

// A function body, for its deduced return type.
template <int N> constexpr auto body() { NEEDS(N); return USE(N); }
using t1 = decltype(body<1>());
// A class definition.
template <int N> struct Cls { static_assert(USE(N) == N); int a[USE(N)]; };
static_assert(sizeof(Cls<2>{}.a) == 2 * sizeof(int));
// A variable's initializer, for its deduced type.
template <int N> const auto var = USE(N);
using t3 = decltype(var<3>);
// A default argument.
template <int N> int darg(int (&)[N], int = USE(N));
extern int a4[4];
using t4 = decltype(darg<4>(a4));
// A default member initializer.
template <int N> struct Nsdmi { char c = USE(N); };
using t5 = decltype(Nsdmi<5>{});
// A lambda body.
using t6 = decltype([] { NEEDS(6); return USE(6); }());
template <int N> auto lam() { return [] { NEEDS(N); return USE(N); }(); }
using t7 = decltype(lam<7>());
// A noexcept-specification.
template <int N> int nx() noexcept(USE(N) == N);
static_assert(noexcept(nx<8>()));
// A constraint, a concept check, a nested requirement.
template <int N> requires(USE(N) == N) int con(Is<N, N>);
using t9 = decltype(con(Is<9, 9>()));
template <int N> concept Con = USE(N) == N;
template <int N> int con2(Is<N, N>) requires Con<N>;
using t10 = decltype(con2(Is<10, 10>()));
template <int N> concept Req = requires { requires USE(N) == N; };
using t11 = decltype(Is<Req<11>, true>());
// An alias template.
template <int N> using Arr = int[USE(N)];
template <int N> int al(Arr<N> *);
using t12 = decltype(al<12>(nullptr));
// Default template arguments.
template <int N, int M = USE(N)> Is<N, M> dta();
using t13 = decltype(dta<13>());
template <int N, class = int[USE(N)]> int dtt();
using t14 = decltype(dtt<14>());
// An explicit-specifier, an enumerator and a bit-field width.
template <int N> struct Mem {
  explicit(USE(N) == N) Mem(int);
  enum E { e = USE(N) };
  int f : USE(N);
};
using t15 = decltype(Mem<15>(1).f + Mem<15>::e);
