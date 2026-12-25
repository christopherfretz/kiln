// The destructor form of p3-member-qualifier-data-member-object-run.cpp: `N::B` of
// `h.p->N::B::~B()` is looked up again in the class of `h.p` at the instantiation (50),
// the one of `this->N::B::~B()` is the definition's (4), as in clang 22 (WP-6021).
// clang 19 looks no qualifier of a destructor name up at the instantiation.
//@ expect: run
//@ min-oracle: 22
//@ stdout: member class 50, local class 50, address 50, this 4, member 4
extern "C" int printf(const char *, ...);
int gone;
struct B1 { ~B1() { gone = 4; } };
struct B2 { ~B2() { gone = 50; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
template <class T> struct C : T, B1 {
  struct H { C *p; };
  C *self;
  void member_class() { H h{this}; h.p->N::B::~B(); }
  void local_class() { struct L { C *p; } l{this}; l.p->N::B::~B(); }
  void address() { C *p = this; (*&p)->N::B::~B(); }
  void by_this() { this->N::B::~B(); }
  void by_member() { self = this; self->N::B::~B(); }
};
struct X : HN, B2 {};
union U { C<X> c; char i; U() : c() {} ~U() {} };
template <class F> int after(F f) { U u; gone = 0; f(u.c); return gone; }
int main() {
  int a = after([](C<X> &c) { c.member_class(); });
  int b = after([](C<X> &c) { c.local_class(); });
  int d = after([](C<X> &c) { c.address(); });
  int e = after([](C<X> &c) { c.by_this(); });
  int f = after([](C<X> &c) { c.by_member(); });
  printf("member class %d, local class %d, address %d, this %d, member %d\n", a, b, d, e, f);
}
