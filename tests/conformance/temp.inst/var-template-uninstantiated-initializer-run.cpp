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
// What the initializer uses itself: the constructor and destructor of a
// temporary, a function template. Nothing for a default template argument that
// is the address of a function template specialization or its name, for what a
// discarded statement or a closure's body names, or for a function body.
template<class U, int N> struct Temporary { int id; Temporary() : id(d<T<N>>.id) {} ~Temporary() { id = d<T<N + 1>>.id; } operator int() const { return id; } };
template<int N> int call() { return d<T<N>>.id; }
template<class U> int temporary = Temporary<int, 11>();
template<class U> int called = call<13>();
template<class U> int named = (call<14>, 1);
template<class U, bool B = (call<15>, true)> struct Operand {};
struct Member { template<class U, bool B = (call<16>, true)> struct Operand {}; template<class U> static inline int value = call<17>(); };
template<class U, auto P = &call<18>> struct Address {};
template<class U, int (*P)() = call<19>> struct Name {};
template<class U, int (&P)() = call<20>> using Alias = U;
template<class U, int (*P)() = call<21>> int function_name() { return 0; }
struct MemberName { template<class U, int (*P)() = call<22>> void f() {} };
template<class U> int parameter(int (*p)() = call<23>);
template<class U> int body() {
  if constexpr (false) return Temporary<int, 24>() + call<26>();
  return Temporary<int, 27>() + call<29>();
}
int discarded() {
  if constexpr (false) { (void)d<T<30>>.id; return Temporary<int, 31>() + call<33>(); }
  return 0;
}
// The parameters of a `requires` expression are in no dependent context
// either.
template<class U> concept Requires = requires(U u, A<&d<T<37>>> *p) { u; };
template<class U> int closure = [] { return Temporary<int, 34>() + d<T<36>>.id; }();
template<class X> X M::m;
int main() {
  for (int i = 1; i <= 10; ++i)
    if (made[i] != (i == 2 ? 2 : i != 7 && i < 9)) return i;
  for (int i = 11; i < 100; ++i)
    if (made[i] != (i <= 17 || i == 37)) return i;
  if (order<int> != 2 || reads<int>() != 1) return 20;
}
