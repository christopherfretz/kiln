//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 13, 14 and 16 instantiate nothing that such an initializer or argument names
// WP-5674: the initializer of a variable template that is not instantiated, and
// the default template argument of an uninstantiated template at namespace
// scope, instantiate the variables and functions they name non-dependently, as
// with clang 22 and 19: the declaration context is not a dependent one
// (docs/status/deviations.md).
#include "Inputs/var-template-use-place.h"
template<class U> T<1> &reference = M::m<T<1>>;
template<class U> int value = M::b<T<2>>.id + d<T<2>>.id;
template<class U> int value<U *> = d<T<3>>.id;
template<class U, T<4> *P = &M::m<T<4>>> int function() { return P->id; }
template<class U, T<5> *P = &d<T<5>>> struct S { static int f() { return P->id; } };
struct N { template<class U> static inline int value = d<T<6>>.id; };
// In a class template the context is dependent: nothing before `D<int>` is
// instantiated, which does not instantiate the initializer of its member
// template or of its static data members and does instantiate the member
// templates' default arguments.
template<class V> struct D {
  template<class U> static inline int value = d<T<7>>.id;
  template<class U, T<8> *P = &d<T<8>>> int function() { return P->id; }
  static inline int inside = A<&d<T<9>>>::f();
  static int outside;
};
template<class V> int D<V>::outside = A<&d<T<10>>>::f();
D<int> object;
// A function: `reads<int>` is instantiated because the initializer of `order`
// names it, before `order<int>`, so the variable that `reads` names is
// constructed first and `order<int>` reads 1 from `runs`. With GCC
// `order<int>` is instantiated first, and it reads 0 (the standard leaves the
// order of the two variables open, [basic.start.dynamic]/1).
inline int runs = 0;
template<int N> struct Count { int id; Count() : id(N) { ++runs; } };
template<class U> int reads() { return d<Count<1>>.id; }
template<class U> int order = reads<int>() + runs;
template<class X> X M::m;
int main() {
  for (int i = 1; i <= 10; ++i)
    if (made[i] != (i == 2 ? 2 : i != 7 && i < 9)) return i;
  if (order<int> != 2 || reads<int>() != 1) return 20;
}
