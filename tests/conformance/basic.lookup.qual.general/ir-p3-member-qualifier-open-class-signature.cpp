// [basic.lookup.qual.general]/3, [temp.dep.type]/5: the qualified name of a member
// of an object whose class is a member class of a class template is dependent, so
// the types of these signatures are known only in the instantiation of `A`:
// `signed char`, not `int`, in the symbol name and in the code. clang 19 and 22 say so;
// kiln took `Base`'s `int` (WP-5792).
//@ expect: ir
//@ std: c++20
struct Base { int m(); int d; };
struct Other { signed char m(); signed char d; };
namespace N { using B = Base; }
struct HN { struct N { using B = Other; }; };
struct X : Base, Other, HN {};
template <class T> struct A {
  struct M : T {};
  struct K;
  template <class U> auto member_class(U, M *m) -> decltype(m->N::B::m()) { return 1; }
  template <class U> auto data(U, M &m) -> decltype(m.N::B::d) { return 2; }
  template <class U> auto incomplete(U, K *m) -> decltype(m->N::B::m()) { return 3; }
  template <class U> static auto bound(U, M *m) -> char (*)[sizeof(m->N::B::m())] { return 0; }
  struct K : T {};
};
void use(A<X> a, A<X>::M *m, A<X>::K *k) {
  a.member_class(1, m);
  a.data(1, *m);
  a.incomplete(1, k);
  A<X>::bound(1, m);
}
