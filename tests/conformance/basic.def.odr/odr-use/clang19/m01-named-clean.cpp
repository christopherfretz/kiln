// WP-5133 odr-use matrix, M01 (clean twin): [basic.def.odr]/4: a function named by a potentially-evaluated expression.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m01-named-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
#include <typeinfo>
namespace n { struct T {}; void adl(T) {} }
void f1() {}
int ov(int) { return 0; }
int ov(long) { return 0; }
int nx() noexcept;
struct Q {};
Q mk();
template <class T> concept Callable = requires { f1(); };
int user() {
  n::T t;
  int s = sizeof(f1(), 0) + sizeof(decltype(ov(1))) + noexcept(nx());
  s += sizeof(adl(t), 0);
  (void)typeid(mk()); // a prvalue: unevaluated
  return s + Callable<int> + requires { ov(1); };
}
