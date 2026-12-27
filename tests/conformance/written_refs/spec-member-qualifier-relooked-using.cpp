// When lookup starts again in the object's class, the first name records
// the class searched without attributing the lookup to F's using-declaration.
// Compare the unchanged lookup in pl and the direct accesses (spec/ast.md §18.9.1).
//@ std: c++20
//@ written-refs: spec-member-qualifier-relooked-using.refs
namespace M { struct B { void f(); }; }
struct E { struct N { typedef E B; }; void f(); };
struct F : E {
  using E::N;
  template <class U> void in(U &t) { namespace N = M; t.N::B::f(); }
  template <class U> void pl(U &t) { t.N::B::f(); }
};
template <class U> void out(U &t) { namespace N = M; t.N::B::f(); }
template <class U> void ty(U &t) { typename U::N::B *p; }
void u(F &f, E &e) { f.in(f); f.in(e); f.pl(f); out(f); ty(f); f.F::N::B::f(); f.N::B::f(); }
