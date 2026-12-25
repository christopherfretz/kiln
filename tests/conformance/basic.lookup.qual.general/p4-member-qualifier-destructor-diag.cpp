// [basic.lookup.qual.general]/4: `F` and `Q` of `x.S::F::~Q()` are looked up in
// what `S` names in the object's class, not in the definition's `S` (WP-5792).
// The texts and lines are clang 22's; clang 19 rejects each with another text.
// g++ 13, 14 and 16.1 accept every line, and so did kiln.
//@ expect: compile-fail
//@ min-oracle: 22
//@ diag: 34 error "no type named 'C' in 'NoQ::N'"
//@ diag: 39 error "no type named 'B' in 'NoF::N'"
//@ diag: 45 error "no type named 'B' in 'Neither::N'"
//@ diag: 50 error "typename specifier refers to non-type member 'B' in 'Variable::N'"
//@ diag: 55 error "no member named '~B2' in 'B1'"
//@ diag: 60 error "'N' (aka 'int') is not a class, namespace, or enumeration"
//@ diag: 66 error "'N::B' (aka 'int') is not a class, namespace, or enumeration"
//@ diag: 72 error "no type named 'Z' in 'Zs::N'"
struct B1 {};
struct B2 {};
template <class> struct Z {};
namespace N {
using B = B1;
using C = B1;
using D = Z<int>;
}  // namespace N
struct NoQ : B1, B2 { struct N { using B = B2; }; };
struct NoF : B1, B2 { struct N { using C = B2; }; };
struct Neither : B1, B2 { struct N {}; };
struct Variable : B1, B2 { struct N { int B; }; };
struct Other : B1, B2 { struct N { using B = B1; using C = B2; }; };
struct NoClass : B1, B2 { typedef int N; };
struct Int : B1, B2 { struct N { using B = int; }; };
struct Zs : Z<int>, Z<char> { struct N { using D = Z<char>; }; };

template <class T> void no_q(T *t) {
  t->N::B::
      ~C();
}
template void no_q(NoQ *);
template <class T> void no_f(T *t) {
  t->N::
      B::
      ~C();
}
template void no_f(NoF *);
template <class T> void neither(T *t) {
  t->N::B::
      ~B();
}
template void neither(Neither *);
template <class T> void variable(T *t) {
  t->N::B::
      ~B();
}
template void variable(Variable *);
template <class T> void other(T *t) {
  t->N::B::
      ~C();
}
template void other(Other *);
template <class T> void no_class(T *t) {
  t->
      N::
      B::~B();
}
template void no_class(NoClass *);
template <class T> void not_class(T *t) {
  t->N::
      B::
      ~B();
}
template void not_class(Int *);
template <class T> void template_name(T *t) {
  t->N::D::
      ~Z();
}
template void template_name(Zs *);
