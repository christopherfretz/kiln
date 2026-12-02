// [dcl.type.elab]/4, [basic.scope.pdecl]/7:
// Tags introduced by elaborated-type-specifiers inside non-friend out-of-line
// class definitions, default arguments, and static member initializers go into
// the qualifier's enclosing namespace (not the lexical namespace `::`), while
// tags inside out-of-line function bodies and constructor member-initializers
// stay in block scope (neither `N::` nor `::`). Matching Clang 19 & 22;
// WP-4055.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 47 error "no type named 'ClassFresh' in the global namespace"
//@ diag: 48 error "no type named 'DefFresh' in the global namespace"
//@ diag: 49 error "no type named 'InitFresh' in the global namespace"
//@ diag: 50 error "no type named 'CtorLocal' in namespace 'n'"
//@ diag: 51 error "no type named 'CtorLocal' in the global namespace"
//@ diag: 52 error "no type named 'MemLocal' in namespace 'n'"
//@ diag: 53 error "no type named 'MemLocal' in the global namespace"
//@ diag: 54 error "no type named 'FreeLocal' in namespace 'n'"
//@ diag: 55 error "no type named 'FreeLocal' in the global namespace"

namespace n {
struct C;
struct D {
  int x;
  D();
  void m();
  static int s;
};
void f(int);
void g();
} // namespace n

struct n::C {
  struct ClassFresh *p;
};
void n::f(int = sizeof(struct DefFresh *)) {}
int n::D::s = sizeof(struct InitFresh *);
n::D::D() : x(sizeof(struct CtorLocal *)) {}
void n::D::m() {
  struct MemLocal *p = nullptr;
  (void)p;
}
void n::g() {
  struct FreeLocal *p = nullptr;
  (void)p;
}

::ClassFresh *bad1 = nullptr;
::DefFresh *bad2 = nullptr;
::InitFresh *bad3 = nullptr;
n::CtorLocal *bad4 = nullptr;
::CtorLocal *bad5 = nullptr;
n::MemLocal *bad6 = nullptr;
::MemLocal *bad7 = nullptr;
n::FreeLocal *bad8 = nullptr;
::FreeLocal *bad9 = nullptr;
