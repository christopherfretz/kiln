// The templates of spec-member-qualifier-data-member.cpp.
struct B1 { int m(); };
struct B2 { int m(); };
struct HN { struct N { using B = B2; }; };
struct Has : B2, HN {};
struct None {};
namespace N { using B = B1; }
template <class T> struct C : T, B1 {
  struct H { C *p; };
  C *self;
  int by_this() { return this->N::B::m(); }
  int by_member() { return self->N::B::m(); }
  int through(H &h) { return h.p->N::B::m(); }
  int address(C *q) { return (*&q)->N::B::m(); }
  int local() {
    struct L { C *p; } l{this};
    return l.p->N::B::m();
  }
};
