//@ expect: run
//@ std: c++20
//@ strict-diags
//@ skip(gcc): GCC instantiates what a non-type template argument in such a template names
// WP-5674 (WP-5901): [temp.inst]/12: a use written in a template not
// instantiated, in a discarded statement, or in a default argument or default
// member initializer that is not used instantiates no variable template
// specialization, whether the template's definition comes before or after the
// use and whether or not it has an initializer: nothing is constructed, and a
// class without a default constructor is no error.
#include "Inputs/var-template-use-place.h"
#define SUM(N) (M::m<T<N>>.id + M::i<T<N>>.id + M::b<T<N>>.id + d<T<N>>.id + M::m<ND<N>>.id + M::b<ND<N>>.id + d<ND<N>>.id)
template<class U> int function() { return SUM(1); }
template<class U> int discarded() { if constexpr (sizeof(U) == 1) return SUM(2); else return 0; }
int called = discarded<int>();
template<class U> int discarded_init() { if constexpr (sizeof(U) == 1) { int z = SUM(3); return z; } else return 0; }
int called_init = discarded_init<int>();
auto generic = [](auto) { return SUM(4); };
template<class U> int nested() { auto l = [](auto) { return SUM(5); }; (void)l; return 0; }
int called_nested = nested<int>();
template<class U> struct S {
  int member() { return SUM(6); }
  template<class V> int member_template() { return SUM(7); }
  static int data;
  static inline int inline_data = SUM(8);
  int with_default(int n = SUM(9)) { return n; }
  int dmi = SUM(10);
  S(int) : dmi(0) {}
  friend int friend_function(S) { return SUM(11); }
};
template<class U> int S<U>::data = SUM(12);
S<int> object(1);
int called_default = object.with_default(0);
template<class U> int template_default(U, int n = SUM(13)) { return n; }
int called_template_default = template_default(1, 0);
template<class U> int unused_template_default(int n = SUM(14));
template<class U> int template_argument() { return A<&M::m<T<15>>>::f() + fa<&M::i<T<15>>>() + A<&M::b<T<15>>>::f() + A<&d<T<15>>>::f(); }
template<class U> int discarded_argument() {
  if constexpr (sizeof(U) == 1) return A<&M::m<T<16>>>::f() + A<&d<T<16>>>::f();
  else return 0;
}
int called_argument = discarded_argument<int>();
// Nor in an unevaluated operand of a template that is instantiated.
template<class U> int unevaluated() { return sizeof(decltype(fa<&d<T<19>>>())) + requires { fa<&M::b<T<20>>>(); } + requires { typename A<&d<T<20>>>; }; }
int called_unevaluated = unevaluated<int>();
template<class U> void local() { static int s = SUM(17); struct L { int f() { return SUM(18); } }; }
template<class X> X M::m;
template<class X> X M::i = X();
int main() {
  for (int i = 0; i < 100; ++i)
    if (made[i]) return i;
}
