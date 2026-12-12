// WP-5133 odr-use matrix, M26 (used twin): the variables an expansion statement declares when it is expanded ([stmt.expand]/5), in and outside a template.
// Spec: spec/ast.md §29.6.5 (D3, declared-from edges): the destructuring form's `[__u...]` is declared by the expansion, not from a declaration of the
// template definition, so it has no edge and is answered by its own records; the iterating form's variables are implicit. The clang19/ twin shares this golden.
//@ odr-uses: ../m26-expansion-statements-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++26
struct P { int a, b; };
constexpr int arr[2] = {1, 2};
P gp{1, 2};
struct R {
  int d[2];
  constexpr const int *begin() const { return d; }
  constexpr const int *end() const { return d + 2; }
};
constexpr R gr{{3, 4}};
// Destructuring: each expansion declares `auto&& [__u...] = range;`. Over a local it is used (e3, n1); over
// `arr` and `gp` it is a reference usable in constant expressions, so naming it is no odr-use (e2, e5).
template <class T> int e2() { int r = 0; template for (constexpr auto v : arr) { r += v; } return r; }
int u2 = e2<int>();
template <class T> int e3() { int r = 0; P p{1, 2}; template for (auto v : p) { r += v; } return r; }
int u3 = e3<int>();
template <class T> int e5() { int r = 0; template for (auto v : gp) { r += v; } return r; }
int u5 = e5<int>();
int n1() { int r = 0; P p{1, 2}; template for (auto v : p) { r += v; } return r; }
// Enumerating: no hidden variable; each element's copy of the for-range-declaration has its edge (e4()::).
template <class T> int e4() { int r = 0; template for (auto [a, b] : {P{1, 2}, P{3, 4}}) { r += a + b; } return r; }
int u4 = e4<int>();
// Iterating: the hidden variables are implicit declarations, not in the dump.
template <class T> int e7() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u7 = e7<int>();
// ADL non-member `begin`/`end` (q:: iterates, in and outside a template): implicit, as in a range-based `for`.
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
} // namespace q
constexpr q::R qr{{1, 2}};
int a1() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
template <class T> int a2() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
int ua2 = a2<int>();
// Only an ADL `begin`, no `end` (w:: is destructured): the probe that decides the form looks `begin` up
// and keeps its mark, a speculative over-approximation (spec/ast.md §29.6.7), which is implicit too.
namespace w {
struct D { int a, b; };
constexpr const int *begin(const D &d) { return &d.a; }
} // namespace w
constexpr w::D dd{1, 2};
int f2() { int r = 0; template for (constexpr int v : dd) { r += v; } return r; }
template <class T> int f3() { int r = 0; template for (constexpr int v : dd) { r += v; } return r; }
int uf3 = f3<int>();
