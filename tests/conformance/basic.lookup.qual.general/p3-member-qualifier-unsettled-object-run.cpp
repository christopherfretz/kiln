// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.3, /5: the object itself, as written. A
// member of an object whose class derives from the current instantiation `C` is not known to
// be a `C`: `l.self` with `struct L : C {} l` (the base of `L` is of dependent type), also
// through a using-declaration; nor is the operand that `__builtin_choose_expr` or `_Generic`
// selects by an operand not known, or that is not known itself. `N` is looked up again in its
// class at the instantiation (50). Inside `L` a name found without `this->`, or with a
// qualifier, is the definition's (4), and so are a cast, a subscript written `0[a]` and the
// object of a friend. clang 19 and 22 agree. GCC keeps the definition's: 4 where it has the form
// (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ stdout: base: arrow 50, reference 50, element 50, star 50, temporary 50, using 50, two 50, pointer 50, array 50, this 50, base of member class 50, using of member class 50
//@ stdout: selected: choose 50, choose by size 50, generic 50, generic by type 50, elvis 50, statement 50
//@ stdout: settled: in base 4, qualified 4, using this 4, using 4, cast 4 4 4, functional cast 4, index first 4, friend 4, choose 4, generic 4, literal 4, copy 4, cleanup 4, variadic 4
extern "C" int printf(const char *, ...);
struct B1 { char d[4]; int m() { return 4; } };
struct B2 { char d[50]; int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
template <class T> struct C : T, B1 {
  C *self = this;
  C &ref = *this;
  C *arr[1] = {this};
  ~C() {}
  struct H { C *p; int z; };
  using CP = C *;

  int arrow() { struct L : C {} l; return l.self->N::B::m(); }
  int reference() { struct L : C {} l; return l.ref.N::B::m(); }
  int element() { struct L : C {} l; return l.arr[0]->N::B::m(); }
  int star() { struct L : C {} l; return (*l.self).N::B::m(); }
  int temporary() { struct L : C {}; return L().self->N::B::m(); }
  int by_using() { struct L : C { using C::self; } l; return l.self->N::B::m(); }
  int two() { struct L : C {}; struct M : L {} m; return m.self->N::B::m(); }
  int pointer() { struct L : C {} l, *q = &l; return q->self->N::B::m(); }
  int array() { struct L : C {} l[1]; return l->self->N::B::m(); }
  int by_this() { struct L : C { int f() { return this->self->N::B::m(); } } l; return l.f(); }
  int of_member() { struct L : H { int f() { return this->p->N::B::m(); } } l{{this, 0}}; return l.f(); }
  int using_member() {
    struct L : H { using H::p; int f() { return p->N::B::m(); } } l{{this, 0}};
    return l.f();
  }

  int choose(H h) { return __builtin_choose_expr(1, h.p, 0)->N::B::m(); }
  int choose_size(H h, C *p) { return __builtin_choose_expr(sizeof(h.z) > 0, p, p)->N::B::m(); }
  int generic(H h) { return _Generic(0, int: h.p)->N::B::m(); }
  int generic_type(H h, C *p) { return _Generic(h.z, default: p)->N::B::m(); }
  int elvis(H h, C *p) { return (h.p ?: p)->N::B::m(); }
  int statement(H h) { return ({ (void)0; h.p; })->N::B::m(); }

  int in_base() { struct L : C { int f() { return self->N::B::m(); } } l; return l.f(); }
  int qualified() { struct L : C { int f() { return this->C::self->N::B::m(); } } l; return l.f(); }
  int using_this() {
    struct L : C { using C::self; int f() { return this->self->N::B::m(); } } l;
    return l.f();
  }
  int using_name() {
    struct L : C { using C::self; int f() { return self->N::B::m(); } } l;
    return l.f();
  }
  int cast() { struct L : C {} l; return static_cast<C &>(l).self->N::B::m(); }
  int c_cast(H h) { return ((C *&)h.p)->N::B::m(); }
  int bit_cast(H h) { return __builtin_bit_cast(C *, h.p)->N::B::m(); }
  int functional(H h) { return CP(h.p)->N::B::m(); }
  int index_first() { C *a[1] = {this}; return 0[a]->N::B::m(); }
  friend int of_friend(C &, C *p) { return p->self->N::B::m(); }
  int choose_other(H h, C *p) { return __builtin_choose_expr(1, p, h.p)->N::B::m(); }
  int generic_other(H h, C *p) { return _Generic(0, int: p, default: h.p)->N::B::m(); }
  int literal(H h) { return (C *){h.p}->N::B::m(); }
  int cleanup() { return ({ C().self; })->N::B::m(); }
  int variadic(C **a, ...) {
    struct L { __builtin_va_list v; } l;
    __builtin_va_start(l.v, a);
    int r = a[__builtin_va_arg(l.v, int)]->N::B::m();
    __builtin_va_end(l.v);
    return r;
  }
  int copy(H h) { return ({ C *q = h.p; q; })->N::B::m(); }
};
int main() {
  static C<X> c;
  C<X>::H h{&c, 0};
  printf("base: arrow %d, reference %d, element %d, star %d, temporary %d, using %d, two %d, "
         "pointer %d, array %d, this %d, base of member class %d, using of member class %d\n",
         c.arrow(), c.reference(), c.element(), c.star(), c.temporary(), c.by_using(), c.two(),
         c.pointer(), c.array(), c.by_this(), c.of_member(), c.using_member());
  printf("selected: choose %d, choose by size %d, generic %d, generic by type %d, elvis %d, "
         "statement %d\n",
         c.choose(h), c.choose_size(h, &c), c.generic(h), c.generic_type(h, &c), c.elvis(h, &c),
         c.statement(h));
  printf("settled: in base %d, qualified %d, using this %d, using %d, cast %d %d %d, "
         "functional cast %d, index first %d, friend %d, choose %d, generic %d, literal %d, "
         "copy %d, cleanup %d, variadic %d\n",
         c.in_base(), c.qualified(), c.using_this(), c.using_name(), c.cast(), c.c_cast(h),
         c.bit_cast(h), c.functional(h), c.index_first(), of_friend(c, &c),
         c.choose_other(h, &c), c.generic_other(h, &c), c.literal(h), c.copy(h), c.cleanup(),
         c.variadic(c.arr, 0));
}
