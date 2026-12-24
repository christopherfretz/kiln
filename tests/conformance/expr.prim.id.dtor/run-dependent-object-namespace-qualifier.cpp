// [basic.lookup.qual.general]/2-4, [expr.prim.id.dtor]/2: in a template,
// `p->N::B::~B()` with `N` a namespace names `N::B`, at the definition and
// in each instantiation, whether `N` is around the template or not. GCC 14
// and 16 agree. clang 19 and 22 accept the ordinary member `p->N::B::m()`
// and `p->::N::B::~B()`, and the template until it is instantiated, then
// report "use of undeclared identifier 'N'" (docs/status/deviations.md,
// WP-5579).
//@ expect: run
//@ strict-diags
//@ oracle: none
//@ xfail(clang): clang 19/22 do not look `N` up unqualified at instantiation (WP-1173)
//@ stdout: calls=3 last=42
extern "C" int printf(const char*, ...);
int calls, last;
namespace N {
struct B {
  int v;
  void m() { last = v; }
  ~B() { ++calls; }
};
template <class T> void enclosing(T* p) { p->N::B::~B(); }
}
namespace other {
template <class T> void outside(T* p) { p->N::B::~B(); }
template <class T> void global(T* p) { p->::N::B::~B(); }
template <class T> void member(T* p) { p->N::B::m(); }
}
union U {
  N::B b;
  U() : b{42} {}
  ~U() {}
};
int main() {
  U u;
  other::member(&u.b);
  N::enclosing(&u.b);
  other::outside(&u.b);
  other::global(&u.b);
  printf("calls=%d last=%d\n", calls, last);
}
