// WP-5141 odr-use matrix, M12 (clean twin): a dependent noexcept operand whose specialization's exception specification nothing needs.
// Spec: spec/ast.md §29.6; no use is recorded. The answer does not depend on the clang level: the clang19/ twin
// shares this golden.
//@ odr-uses: ../m12-constant-evaluation-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
// The same specializations when nothing needs their exception specifications: g<int> and
// h<int> are declared by explicit instantiation declarations, k<int> is queried only in a
// template no one instantiates, and nt<int>, pick(int) and nq<int> are named only in
// unevaluated operands. Each answers not-used.
template <class T> constexpr bool nt() { return true; }
template <class T> void g() noexcept(nt<T>()) {}
extern template void g<int>();
static_assert(sizeof(nt<int>()) == sizeof(bool));
constexpr bool pick(int) { return true; }
constexpr bool pick(long) { return false; }
template <class T> void h() noexcept(pick(T())) {}
extern template void h<int>();
static_assert(sizeof(pick(0)) == sizeof(bool));
template <class T> constexpr bool nq() { return true; }
template <class T> void k() noexcept(nq<T>()) {}
template <class T> bool q() { return noexcept(k<T>()); }
static_assert(sizeof(nq<int>()) == sizeof(bool));
