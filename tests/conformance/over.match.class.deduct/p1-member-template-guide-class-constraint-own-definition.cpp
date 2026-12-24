// [over.match.class.deduct]/1: a member class template defined for one
// enclosing specialization ([temp.expl.spec]/16). A constrained one is
// rejected as in clang 22, though its constraint is the same (clang 19 and
// GCC accept it); the implicit guides formed all the same come from its own
// definition and check its own constraint, as before WP-6256.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang 19 and 22 take the guides from the original's constructors; clang 19 accepts the redeclarations
//@ diag: 18:40 error "requires clause differs in template redeclaration"
//@ diag: 22:23 error "type constraint differs in template redeclaration"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class T> concept Two = sizeof(T) == 2;
template <class O> struct M {
  template <class T> requires(sizeof(T) == 2) struct G { G(T); };
  template <Two T> struct A { T t; int i; };
};
template <> template <class T> requires(sizeof(T) == 2) struct M<Y>::G {
  G(T, int);
  template <class U> G(U, T, int);
};
template <> template <Two T> struct M<Y>::A { T t; };
#define PICK(name, ...)                                                                        \
  template <class T> constexpr auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }        \
  template <class T> constexpr int name(...) { return 2; }
PICK(ctor, M<Y>::G(T{}, 1))
PICK(ctort, M<Y>::G(1, T{}, 1))
PICK(agg, M<Y>::A{T{}})
static_assert(ctor<Z>(0) == 1 && ctort<Z>(0) == 1 && agg<Z>(0) == 1);
static_assert(ctor<Y>(0) == 2 && ctort<Y>(0) == 2 && agg<Y>(0) == 2);
