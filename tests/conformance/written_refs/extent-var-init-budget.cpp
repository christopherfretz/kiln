// The body walk of a variable's initializer has a budget of 4096 expression
// and statement nodes (WP-5824, spec/ast.md §18.14.11). A walk that reaches
// it proves nothing and charges the variable: over-reporting. Each `cN` has
// about 390 nodes and none reads anything a key would have to name. `RA`
// (8 functions) stays complete, `RB` (13) is charged; `QA` and `QB` are the
// twins of type `int`, with the same verdicts.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-budget.refs

#define N4 + n + n + n + n
#define N16 N4 N4 N4 N4
#define N64 N16 N16 N16 N16
template <int N> struct I { static constexpr int n = N; };
constexpr int c0(int n) { return n; }
constexpr int c1(int n) { return c0(0) N64 N64; }
constexpr int c2(int n) { return c1(0) N64 N64; }
constexpr int c3(int n) { return c2(0) N64 N64; }
constexpr int c4(int n) { return c3(0) N64 N64; }
constexpr int c5(int n) { return c4(0) N64 N64; }
constexpr int c6(int n) { return c5(0) N64 N64; }
constexpr int c7(int n) { return c6(0) N64 N64; }
constexpr int c8(int n) { return c7(0) N64 N64; }
constexpr int c9(int n) { return c8(0) N64 N64; }
constexpr int c10(int n) { return c9(0) N64 N64; }
constexpr int c11(int n) { return c10(0) N64 N64; }
constexpr int c12(int n) { return c11(0) N64 N64; }
constexpr int c13(int n) { return c12(0) N64 N64; }
template <class T> constexpr T va = c8(0);
template <class T> using RA = I<va<T>>;
using ra = RA<int>;
template <class T> constexpr T vb = c13(0);
template <class T> using RB = I<vb<T>>;
using rb = RB<int>;
template <class T> constexpr int ia = c8(0);
template <class T> using QA = I<ia<T>>;
using qa = QA<int>;
template <class T> constexpr int ib = c13(0);
template <class T> using QB = I<ib<T>>;
using qb = QB<int>;
static_assert(ra::n == 0 && rb::n == 0 && qa::n == 0 && qb::n == 0);
