// [dcl.type.elab]/4, [basic.scope.pdecl]/7:
// Tags introduced by elaborated-type-specifiers inside non-friend out-of-line
// class definitions, default arguments, and static member initializers go into
// the qualifier's enclosing namespace (not the lexical namespace `::`), while
// tags inside out-of-line function bodies and constructor member-initializers
// stay in block scope (neither `N::` nor `::`). Matching Clang 19 & 22;
// WP-4055.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 47 error "no struct named 'ClassFresh' in the global namespace"
//@ diag: 48 error "no struct named 'DefFresh' in the global namespace"
//@ diag: 49 error "no struct named 'InitFresh' in the global namespace"
//@ diag: 50 error "no struct named 'CtorLocal' in namespace 'n'"
//@ diag: 51 error "no struct named 'CtorLocal' in the global namespace"
//@ diag: 52 error "no struct named 'MemLocal' in namespace 'n'"
//@ diag: 53 error "no struct named 'MemLocal' in the global namespace"
//@ diag: 54 error "no struct named 'FreeLocal' in namespace 'n'"
//@ diag: 55 error "no struct named 'FreeLocal' in the global namespace"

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

struct ::ClassFresh *bad1 = nullptr;
struct ::DefFresh *bad2 = nullptr;
struct ::InitFresh *bad3 = nullptr;
struct n::CtorLocal *bad4 = nullptr;
struct ::CtorLocal *bad5 = nullptr;
struct n::MemLocal *bad6 = nullptr;
struct ::MemLocal *bad7 = nullptr;
struct n::FreeLocal *bad8 = nullptr;
struct ::FreeLocal *bad9 = nullptr;
