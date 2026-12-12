// WP-5133 odr-use matrix, M21 (clean twin): a block-scope `extern` in a template that no instantiation declares, and a variable of the same name in another namespace.
// Spec: spec/ast.md §29.6.5 (D3, declared-from edges); `hh` and `::hr` answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m21-block-scope-extern-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
template <int *> struct X {};
// No instantiation declares `hh` from the template's declaration: `hh` is
// not used (the template's own declaration is held, fail-closed).
template <class T> int c1() { extern int hh; X<&hh> x; (void)x; return 0; }
int hh;
// The instantiation declares `M::hr`, not the variable of the same name in
// the global namespace.
namespace M {
template <class T> int c2() { extern int hr; X<&hr> x; (void)x; return 0; }
} // namespace M
int w = M::c2<int>();
namespace M { int hr; }
int hr;
