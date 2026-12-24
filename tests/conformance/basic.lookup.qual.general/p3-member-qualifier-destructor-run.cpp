// [basic.lookup.qual.general]/2-4, [temp.dep.type]/5.2: in `x.S::F::~Q()` `S`
// is looked up in the object's class as the first name of any member access's
// qualifier is, and `F` and `Q` are looked up in what it names there (WP-5792).
// clang 22 gives these values; clang 19 rejects each form whose `S` the class of
// the instantiation supplies. g++ 13, 14 and 16.1 look nothing up again (1), and
// so did kiln.
//@ expect: run
//@ min-oracle: 22
//@ stdout: object=2 pointer=2 local=2 local_pointer=2 member_class=2 two_names=2 alias_template=2 injected=2 only_in_class=2 first_only_in_class=2 same=1 closed=1 this_object=1
extern "C" int printf(const char *, ...);
int r;
struct B1 { ~B1() { r = 1; } };
struct B2 { ~B2() { r = 2; } };
template <class T> struct Z;
template <> struct Z<int> { ~Z() { r = 1; } };
template <> struct Z<char> { ~Z() { r = 2; } };
namespace N {
using B = B1;
using W = B1;
using V = B1;
using Z = ::Z<int>;
template <class T> using TZ = ::Z<int>;
}  // namespace N
struct HN {
  struct N {
    using B = B2;
    using W = B2;
    using V = B2;
    using Only = B2;
    using Z = ::Z<char>;
    template <class T> using TZ = ::Z<char>;
  };
};
struct X : B1, B2, Z<int>, Z<char>, HN {};
struct Same : B1, B2 { struct N { using B = B1; }; };

// Storage that is never destroyed: the calls destroy one base.
template <class T> union Box { Box() : t() {} ~Box() {} T t; };

template <class T> int object(T &t) { t.N::B::~B(); return r; }
template <class T> int pointer(T *t) { t->N::B::~B(); return r; }
template <class T> int local() {
  struct L : T {};
  static Box<L> l;
  l.t.N::B::~B();
  return r;
}
template <class T> int local_pointer() {
  struct L : T {};
  static Box<L> l;
  L *p = &l.t;
  p->N::B::~B();
  return r;
}
template <class T> struct A {
  struct M : B1 {};
  int f(M &m) { m.N::B::~B(); return r; }
};
template <> struct A<int>::M : X {};
template <class T> int two_names(T *t) { t->N::W::~V(); return r; }
template <class T> int alias_template(T *t) { t->N::template TZ<int>::~TZ<int>(); return r; }
template <class T> int injected(T *t) { t->N::Z::~Z(); return r; }
template <class T> int only_in_class(T *t) { t->N::Only::~Only(); return r; }
template <class T> int first_only_in_class(T *t) { t->HN::N::Only::~Only(); return r; }
template <class T> int closed() {
  struct L : X {};
  static Box<L> l;
  l.t.::N::B::~B();
  return r;
}
// The current instantiation: what the definition found stands.
template <class T> struct C : T {
  int f() { this->N::B::~B(); return r; }
};

int main() {
  static Box<X> x;
  static Box<Same> same;
  static Box<A<int>::M> m;
  static Box<C<X>> c;
  printf("object=%d", object(x.t));
  printf(" pointer=%d", pointer(&x.t));
  printf(" local=%d", local<X>());
  printf(" local_pointer=%d", local_pointer<X>());
  printf(" member_class=%d", A<int>().f(m.t));
  printf(" two_names=%d", two_names(&x.t));
  printf(" alias_template=%d", alias_template(&x.t));
  printf(" injected=%d", injected(&x.t));
  printf(" only_in_class=%d", only_in_class(&x.t));
  printf(" first_only_in_class=%d", first_only_in_class(&x.t));
  printf(" same=%d", pointer(&same.t));
  printf(" closed=%d", closed<X>());
  printf(" this_object=%d\n", c.t.f());
}
