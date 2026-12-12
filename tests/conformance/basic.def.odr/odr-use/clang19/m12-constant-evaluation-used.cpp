// WP-5133 odr-use matrix, M12 (used twin): [basic.def.odr]/4: a potentially-evaluated expression that is only constant-evaluated is an odr-use.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m12-constant-evaluation-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
constexpr int c1() { return 1; }
constexpr int c2() { return 2; }
constexpr int c3() { return 3; }
constexpr int c4() { return 4; }
constexpr int c5() { return 5; }
constexpr int c6() { return 6; }
constexpr int c7() { return 8; }
constexpr int c8() { return 8; }
consteval int c9() { return 9; }
constexpr int c11() { return 11; }
constexpr int v = c1();
static_assert(c2() == 2);
int arr[c3()];
template <int> struct TI {};
TI<c4()> ti;
enum E { e = c5() };
struct BF { int b : c6(); };
alignas(c7()) char al;
void ne() noexcept(c8() == 8);
int im = c9();
constexpr int c10() {
  if consteval {
    return c11();
  } else {
    return 0;
  }
}
// A dependent noexcept operand ([except.spec]/13, /14): instantiating a specialization's
// exception specification, needed by a call, constant-evaluates its operand, which odr-uses
// what it names: nt<int> through a call of g<int>, pick(int) chosen by overload resolution at
// instantiation, and nq<int> through the spec a noexcept query on k<int> needs (k<int> itself
// is only named in the unevaluated operand).
template <class T> constexpr bool nt() { return true; }
template <class T> void g() noexcept(nt<T>()) {}
void use_g() { g<int>(); }
constexpr bool pick(int) { return true; }
constexpr bool pick(long) { return false; }
template <class T> void h() noexcept(pick(T())) {}
void use_h() { h<int>(); }
template <class T> constexpr bool nq() { return true; }
template <class T> void k() noexcept(nq<T>()) {}
bool use_k() { return noexcept(k<int>()); }
