// [basic.lookup.qual.general]/2-3, reduced: the object of `h.p->N::B::m()` is a `C`
// in `C`, reached through the data member `p` of a member class or a local class.
// kiln and g++ 13, 14 and 16.1 keep the definition's `N` (4), as for `this->`. A known
// difference: WP-6021 will change the expected values of the first four to 50, and
// `this` stays 4 (docs/status/deviations.md).
//@ skip(clang): clang 19 and 22 look `N` up again (50) in all but `this->`
//@ expect: run
//@ stdout: member class 4, dereferenced 4, element 4, local class 4, this 4
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
template <class T> struct C : T, B1 {
  struct H { C *p; C *a[2]; };
  int member_class() { H h{this}; return h.p->N::B::m(); }
  int dereferenced() { H h{this}; return (*h.p).N::B::m(); }
  int element() { H h{}; h.a[0] = this; return h.a[0]->N::B::m(); }
  int local_class() { struct L { C *p; } l{this}; return l.p->N::B::m(); }
  int self() { return this->N::B::m(); }
};
int main() {
  C<X> c;
  printf("member class %d, dereferenced %d, element %d, local class %d, this %d\n",
         c.member_class(), c.dereferenced(), c.element(), c.local_class(), c.self());
}
