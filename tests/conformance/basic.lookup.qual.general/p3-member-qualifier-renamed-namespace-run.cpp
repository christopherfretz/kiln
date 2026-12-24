// [basic.lookup.qual.general]/2-3: the first name of a member access's qualifier is
// looked up in the class of the object, then where the expression is. Renaming the
// namespace `legacy` to `acme`, with every use of it, changes which class `m` is
// called on when a class derived from has a member of one of the two names: in
// `found_before` that member is found under the old name and missed under the new one,
// `missed_after`; in `missed_before` and `found_after` it is the other way round
// (WP-5661). `by_this` and `by_reference_to_this` are the current instantiation, whose
// qualifier the definition decides, and `Plain` has neither name.
// clang 19 and 22 agree on every value; g++ 13 and 16.1 give what the definition finds
// for each (4, 4, 1, 1).
//@ expect: run
//@ stdout: found_before Hides: 50 50 50 50 50 50 50 50 4 4
//@ stdout: found_before Plain: 4 4 4 4 4 4 4 4 4 4
//@ stdout: missed_after Hides: 4 4 4 4 4 4 4 4 4 4
//@ stdout: missed_after Plain: 4 4 4 4 4 4 4 4 4 4
//@ stdout: missed_before Hides: 1 1 1 1 1 1 1 1 1 1
//@ stdout: missed_before Plain: 1 1 1 1 1 1 1 1 1 1
//@ stdout: found_after Hides: 2 2 2 2 2 2 2 2 1 1
//@ stdout: found_after Plain: 1 1 1 1 1 1 1 1 1 1
extern "C" int printf(const char *, ...);

namespace found_before {
namespace legacy { struct B { int m() { return 4; } }; struct OB { int m() { return 50; } }; }
struct Hides : legacy::OB { struct legacy { typedef found_before::legacy::OB B; }; };
struct Plain {};
template <class T> struct C : T, legacy::B {
  struct H { C *p; C &r; };
  struct HA { C *a[1]; };
  int arrow() { H h{this, *this}; return h.p->legacy::B::m(); }
  int parenthesized() { H h{this, *this}; return (h.p)->legacy::B::m(); }
  int dereferenced() { H h{this, *this}; return (*h.p).legacy::B::m(); }
  int pointer_to_member_class() { H h{this, *this}; H *hp = &h; return hp->p->legacy::B::m(); }
  int array() { HA h{{this}}; return h.a[0]->legacy::B::m(); }
  int temporary() { return H{this, *this}.p->legacy::B::m(); }
  int local_class() { struct L { C *p; } l{this}; return l.p->legacy::B::m(); }
  int reference() { H h{this, *this}; return h.r.legacy::B::m(); }
  int by_this() { return this->legacy::B::m(); }
  int by_reference_to_this() { C &r = *this; return r.legacy::B::m(); }
};
}  // namespace found_before

namespace missed_after {
namespace acme { struct B { int m() { return 4; } }; struct OB { int m() { return 50; } }; }
struct Hides : acme::OB { struct legacy { typedef acme::OB B; }; };
struct Plain {};
template <class T> struct C : T, acme::B {
  struct H { C *p; C &r; };
  struct HA { C *a[1]; };
  int arrow() { H h{this, *this}; return h.p->acme::B::m(); }
  int parenthesized() { H h{this, *this}; return (h.p)->acme::B::m(); }
  int dereferenced() { H h{this, *this}; return (*h.p).acme::B::m(); }
  int pointer_to_member_class() { H h{this, *this}; H *hp = &h; return hp->p->acme::B::m(); }
  int array() { HA h{{this}}; return h.a[0]->acme::B::m(); }
  int temporary() { return H{this, *this}.p->acme::B::m(); }
  int local_class() { struct L { C *p; } l{this}; return l.p->acme::B::m(); }
  int reference() { H h{this, *this}; return h.r.acme::B::m(); }
  int by_this() { return this->acme::B::m(); }
  int by_reference_to_this() { C &r = *this; return r.acme::B::m(); }
};
}  // namespace missed_after

namespace missed_before {
namespace legacy { struct B { int m() { return 1; } }; struct OB { int m() { return 2; } }; typedef B Base; }
struct Hides { struct acme { typedef legacy::OB Base; }; };
struct Plain {};
template <class T> struct C : T, legacy::B, legacy::OB {
  struct H { C *p; C &r; };
  struct HA { C *a[1]; };
  int arrow() { H h{this, *this}; return h.p->legacy::Base::m(); }
  int parenthesized() { H h{this, *this}; return (h.p)->legacy::Base::m(); }
  int dereferenced() { H h{this, *this}; return (*h.p).legacy::Base::m(); }
  int pointer_to_member_class() { H h{this, *this}; H *hp = &h; return hp->p->legacy::Base::m(); }
  int array() { HA h{{this}}; return h.a[0]->legacy::Base::m(); }
  int temporary() { return H{this, *this}.p->legacy::Base::m(); }
  int local_class() { struct L { C *p; } l{this}; return l.p->legacy::Base::m(); }
  int reference() { H h{this, *this}; return h.r.legacy::Base::m(); }
  int by_this() { return this->legacy::Base::m(); }
  int by_reference_to_this() { C &r = *this; return r.legacy::Base::m(); }
};
}  // namespace missed_before

namespace found_after {
namespace acme { struct B { int m() { return 1; } }; struct OB { int m() { return 2; } }; typedef B Base; }
struct Hides { struct acme { typedef found_after::acme::OB Base; }; };
struct Plain {};
template <class T> struct C : T, acme::B, acme::OB {
  struct H { C *p; C &r; };
  struct HA { C *a[1]; };
  int arrow() { H h{this, *this}; return h.p->acme::Base::m(); }
  int parenthesized() { H h{this, *this}; return (h.p)->acme::Base::m(); }
  int dereferenced() { H h{this, *this}; return (*h.p).acme::Base::m(); }
  int pointer_to_member_class() { H h{this, *this}; H *hp = &h; return hp->p->acme::Base::m(); }
  int array() { HA h{{this}}; return h.a[0]->acme::Base::m(); }
  int temporary() { return H{this, *this}.p->acme::Base::m(); }
  int local_class() { struct L { C *p; } l{this}; return l.p->acme::Base::m(); }
  int reference() { H h{this, *this}; return h.r.acme::Base::m(); }
  int by_this() { return this->acme::Base::m(); }
  int by_reference_to_this() { C &r = *this; return r.acme::Base::m(); }
};
}  // namespace found_after

template <class C> void print(const char *name) {
  C c;
  printf("%s:", name);
  int v[] = {c.arrow(), c.parenthesized(), c.dereferenced(), c.pointer_to_member_class(), c.array(), c.temporary(), c.local_class(), c.reference(), c.by_this(), c.by_reference_to_this()};
  for (int i : v) printf(" %d", i);
  printf("\n");
}
int main() {
  print<found_before::C<found_before::Hides>>("found_before Hides");
  print<found_before::C<found_before::Plain>>("found_before Plain");
  print<missed_after::C<missed_after::Hides>>("missed_after Hides");
  print<missed_after::C<missed_after::Plain>>("missed_after Plain");
  print<missed_before::C<missed_before::Hides>>("missed_before Hides");
  print<missed_before::C<missed_before::Plain>>("missed_before Plain");
  print<found_after::C<found_after::Hides>>("found_after Hides");
  print<found_after::C<found_after::Plain>>("found_after Plain");
}
