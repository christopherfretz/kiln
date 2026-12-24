// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.3: the object of
// `h.p->N::B::m()` is a `C` in `C`, but `p` is a member of a member or local class
// that does not enclose the access, so a specialization of that class can declare
// it differently and the object is not known to be of the current instantiation.
// `N` is looked up again in its class at the instantiation (50), as in clang 19 and
// 22; so it is when an operator other than `*`, `++`, `--` or `[]` gives the object.
// The definition's `N` stands (4) for `this`, a variable, a data member of
// `C` itself, a cast, and in the member functions of `H`. g++ 13, 14 and 16.1 keep
// the definition's in every form: 4 (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ stdout: member class: arrow 50, paren 50, star 50, reference 50, through pointer 50, twice 50
//@ stdout: element 50, index first 50, temporary 50, new 50, array 50, static member 50
//@ stdout: nested 50, base 50, dependent base 50, union 50, anonymous union 50, member of C 50
//@ stdout: written C<T> 50, address 50, increment 50 50, statement 50 50, index 50
//@ stdout: local class: arrow 50, reference 50, element 50, temporary 50, unnamed union 50
//@ stdout: places: lambda 50, generic lambda 50, template 50, default argument 50, initializer 50, friend 50, friend template 50, parameter 50
//@ stdout: operators: comma 50, conditional 50, assignment 50, plus 50, address 50 50, member pointer 50
//@ stdout: current: this 4, member 4, through this 4, element 4 4, anonymous union 4, static 4, variable 4, cast 4 4, new 4, increment 4, statement 4
//@ stdout: in H: own 4, this 4, other object 4, nested 4, outside 4, lambda 4 4, template 4, local 4
//@ stdout: types: sizeof 50, signature 50, this 4
extern "C" int printf(const char *, ...);
void *operator new(decltype(sizeof 0), void *p) noexcept { return p; }
struct B1 { char d[4]; int m() { return 4; } };
struct B2 { char d[50]; int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
template <class T> struct C : T, B1 {
  struct H {
    C *p; C *a[2]; H *hp;
    static inline C *s;
    int own() { return p->N::B::m(); }
    int by_this() { return this->p->N::B::m(); }
    int other(H &h) { return h.p->N::B::m(); }
    struct K { int nested(H &h) { return h.p->N::B::m(); } };
    int outside();
    int lambda() { return [this] { return p->N::B::m(); }(); }
    int generic() { return [this](auto) { return p->N::B::m(); }(0); }
    template <class U> int templ(U, H *h) { return h->p->N::B::m(); }
    friend int friend_of(H &h) { return h.p->N::B::m(); }
    template <class U> friend int friend_template(H &h, U) { return h.p->N::B::m(); }
  };
  struct R { C &r; };
  struct A { C a[1]; };
  struct O { H h; };
  struct D : H { };
  struct E : T { C *p; };
  union V { C *p; int i; };
  struct W { union { C *p; int i; }; };
  struct S { C<T> *p; };
  H member;
  C *self;
  C *array[2];
  union { C *up; int ui; };
  static inline C *sp;
  int initialized = H{this}.p->N::B::m();

  int arrow() { H h{this}; return h.p->N::B::m(); }
  int paren() { H h{this}; return (h.p)->N::B::m(); }
  int star() { H h{this}; return (*h.p).N::B::m(); }
  int reference() { R r{*this}; return r.r.N::B::m(); }
  int pointer() { H h{this}, *q = &h; return q->p->N::B::m(); }
  int twice() { H h{this}, g{nullptr, {}, &h}; return g.hp->p->N::B::m(); }
  int element() { H h{nullptr, {this}}; return h.a[0]->N::B::m(); }
  int index_first() { H h{nullptr, {this}}; return 0[h.a]->N::B::m(); }
  int temporary() { return H{this}.p->N::B::m(); }
  int by_new() { alignas(H) char b[sizeof(H)]; H *h = new (b) H{this}; return h->p->N::B::m(); }
  int of_array() { A *q = reinterpret_cast<A *>(this); return q->a->N::B::m(); }
  int of_static() { H h{}; h.s = this; return h.s->N::B::m(); }
  int nested() { O o{{this}}; return o.h.p->N::B::m(); }
  int base() { D d{{this}}; return d.p->N::B::m(); }
  int dependent_base() { E e{{}, this}; return e.p->N::B::m(); }
  int of_union() { V v{this}; return v.p->N::B::m(); }
  int anonymous() { W w{{this}}; return w.p->N::B::m(); }
  int of_member() { member.p = this; return member.p->N::B::m(); }
  int written() { S s{this}; return s.p->N::B::m(); }
  int address() { H h{this}; return (*&h.p)->N::B::m(); }
  int post() { H h{this}; return (h.p++)->N::B::m(); }
  int pre() { H h{this - 1}; return (++h.p)->N::B::m(); }
  int statement() { H h{this}; return ({ h.p; })->N::B::m(); }
  int statements() { H h{this}; return ({ int k = 0; (void)k; h.p; })->N::B::m(); }
  int index() { struct I { int i; } i{0}; C *a[1] = {this}; return a[i.i]->N::B::m(); }

  int local() { struct L { C *p; } l{this}; return l.p->N::B::m(); }
  int local_reference() { struct L { C &r; } l{*this}; return l.r.N::B::m(); }
  int local_element() { struct L { C *a[1]; } l{{this}}; return l.a[0]->N::B::m(); }
  int local_temporary() { struct L { C *p; }; return L{this}.p->N::B::m(); }
  int unnamed() { union { C *p; int i; } u{this}; return u.p->N::B::m(); }

  int lambda() { H h{this}; return [&] { return h.p->N::B::m(); }(); }
  int generic() { H h{this}; return [&](auto) { return h.p->N::B::m(); }(0); }
  template <class U> int templ(H &h, U) { return h.p->N::B::m(); }
  int argument(H h, int i = 0) { return i + h.p->N::B::m(); }
  int parameter(H h) { return h.p->N::B::m(); }

  int comma() { C *p = this; return ((void)0, p)->N::B::m(); }
  int conditional() { C *p = this; return (p ? p : this)->N::B::m(); }
  int assignment() { C *p; return (p = this)->N::B::m(); }
  int plus() { C *p = this; return (p + 0)->N::B::m(); }
  int of_address() { C &c = *this; return (&c)->N::B::m(); }
  int of_address_star() { C *p = this; return (*&p)->N::B::m(); }
  int member_pointer() { self = this; C *C::*q = &C::self; return (this->*q)->N::B::m(); }

  int by_this() { return this->N::B::m(); }
  int by_self() { self = this; return self->N::B::m(); }
  int this_self() { self = this; return this->self->self->N::B::m(); }
  int own_element() { array[0] = this; return array[0]->N::B::m(); }
  int sized_element() { array[0] = this; return array[sizeof(T) * 0]->N::B::m(); }
  int own_union() { up = this; return up->N::B::m(); }
  int own_static() { sp = this; return this->sp->N::B::m(); }
  int variable() { H h{this}; C *p = h.p; return p->N::B::m(); }
  int cast() { H h{this}; return static_cast<C *>(h.p)->N::B::m(); }
  int c_cast() { H h{this}; return ((C *)h.p)->N::B::m(); }
  int fresh(void *b) { return (new (b) C)->N::B::m(); }
  int own_pre() { C *p = this - 1; return (++p)->N::B::m(); }
  int own_statement() { C *p = this; return ({ p; })->N::B::m(); }
  int size() { H h{this}; return sizeof(h.p->N::B::d); }
  int this_size() { return sizeof(this->N::B::d); }
  static auto signature(H h) -> decltype((h.p->N::B::d)) { return h.p->N::B::d; }
  int in_local() {
    struct L { C *p; int f(L *l) { return l->p->N::B::m(); } } l{this};
    return l.f(&l);
  }
};
template <class T> int C<T>::H::outside() { return p->N::B::m(); }
int main() {
  using D = C<X>;
  static D c;
  alignas(D) static char space[sizeof(D)];
  D::H h{&c};
  D::H::K k;
  printf("member class: arrow %d, paren %d, star %d, reference %d, through pointer %d, twice %d\n",
         c.arrow(), c.paren(), c.star(), c.reference(), c.pointer(), c.twice());
  printf("element %d, index first %d, temporary %d, new %d, array %d, static member %d\n",
         c.element(), c.index_first(), c.temporary(), c.by_new(), c.of_array(), c.of_static());
  printf("nested %d, base %d, dependent base %d, union %d, anonymous union %d, member of C %d\n",
         c.nested(), c.base(), c.dependent_base(), c.of_union(), c.anonymous(), c.of_member());
  printf("written C<T> %d, address %d, increment %d %d, statement %d %d, index %d\n", c.written(),
         c.address(), c.post(), c.pre(), c.statement(), c.statements(), c.index());
  printf("local class: arrow %d, reference %d, element %d, temporary %d, unnamed union %d\n",
         c.local(), c.local_reference(), c.local_element(), c.local_temporary(), c.unnamed());
  printf("places: lambda %d, generic lambda %d, template %d, default argument %d, initializer %d, "
         "friend %d, friend template %d, parameter %d\n",
         c.lambda(), c.generic(), c.templ(h, 0), c.argument(h), c.initialized, friend_of(h),
         friend_template(h, 0), c.parameter(h));
  printf("operators: comma %d, conditional %d, assignment %d, plus %d, address %d %d, "
         "member pointer %d\n",
         c.comma(), c.conditional(), c.assignment(), c.plus(), c.of_address(), c.of_address_star(),
         c.member_pointer());
  printf("current: this %d, member %d, through this %d, element %d %d, anonymous union %d, "
         "static %d, variable %d, cast %d %d, new %d, increment %d, statement %d\n",
         c.by_this(), c.by_self(), c.this_self(), c.own_element(), c.sized_element(),
         c.own_union(), c.own_static(), c.variable(), c.cast(), c.c_cast(), c.fresh(space),
         c.own_pre(), c.own_statement());
  printf("in H: own %d, this %d, other object %d, nested %d, outside %d, lambda %d %d, "
         "template %d, local %d\n",
         h.own(), h.by_this(), h.other(h), k.nested(h), h.outside(), h.lambda(), h.generic(),
         h.templ(0, &h), c.in_local());
  printf("types: sizeof %d, signature %d, this %d\n", c.size(), (int)sizeof(D::signature(h)),
         c.this_size());
}
