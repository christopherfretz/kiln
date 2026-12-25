//@ expect: run
//@ std: c++20
// WP-5674: [temp.inst]/7: the instantiation of a template makes the uses its
// definition writes: one object, constructed once, wherever the use is
// written and whether the variable's template is defined before or after it.
#include "Inputs/var-template-use-place.h"
#define SUM(N) (M::m<T<N>>.id + M::i<T<N>>.id + M::b<T<N>>.id + d<T<N>>.id)
#define ARGS(X, N) (X(M::m<T<N>>) + X(M::i<T<N>>) + X(M::b<T<N>>) + X(d<T<N>>))
#define ARG(V) A<&V>::f()
#define FARG(V) fa<&V>()
template<class U> int function() { return SUM(1); }
template<class U> int taken() { if constexpr (sizeof(U) == 4) return SUM(2); else return 0; }
auto generic = [](auto) { return SUM(3); };
template<class U> int nested() { return [](auto) { return SUM(4); }(1); }
template<class U> int closure() { return [] { return SUM(5); }(); }
template<class U> struct S {
  int member() { return SUM(6); }
  template<class V> int member_template() { return SUM(7); }
  static int data;
  static inline int inline_data = SUM(8);
  int x;
  S() : x(SUM(9)) {}
  ~S() { sink = SUM(10); }
  friend int friend_function(S &) { return SUM(11); }
  static int sink;
  int local() { struct L { int f() { return SUM(13); } }; return L().f(); }
  virtual int virtual_function() { return SUM(14); }
};
template<class U> int S<U>::data = SUM(12);
template<class U> int S<U>::sink;
template<class U> int template_argument() { return ARGS(ARG, 15); }
template<class U> int function_argument() { return ARGS(FARG, 16); }
template<class U> struct SA { int f() { return ARGS(ARG, 17); } };
auto generic_argument = [](auto) { return ARGS(ARG, 18); };
template<class U> int nested_argument() { return [](auto) { return ARGS(ARG, 19); }(1); }
// The same argument first in a discarded statement.
template<class U> int twice() { if constexpr (sizeof(U) == 1) return ARGS(ARG, 20); return ARGS(ARG, 20); }
// Outside a function body.
template<class U> struct Member { A<&M::m<T<21>>> a; A<&M::i<T<21>>> b; A<&M::b<T<21>>> c; A<&d<T<21>>> e; int f() { return a.f() + b.f() + c.f() + e.f(); } };
template<class U> struct Base : A<&M::m<T<22>>> {};
template<class U> using Alias = A<&M::m<T<23>>>;
template<class U, auto *P = &M::m<T<24>>> int default_argument() { return P->id; }
template<class U> int variable = SUM(25);
template<class U> int statics() { static int s = SUM(26); return s; }
template<class U> int constants() { constexpr T<27> *p = &M::m<T<27>>; return p->id; }
template<class X> X M::m;
template<class X> X M::i = X();
[[gnu::destructor]] static void balanced() { for (int i = 0; i < 100; ++i) if (made[i] != gone[i]) _Exit(50); }
int main() {
  if (function<int>() != 4 || taken<int>() != 8 || generic(1) != 12 || nested<int>() != 16 || closure<int>() != 20) return 1;
  {
    S<int> s;
    if (s.member() != 24 || s.member_template<int>() != 28 || s.data != 48 || s.inline_data != 32 || s.x != 36) return 2;
    if (friend_function(s) != 44 || s.local() != 52 || s.virtual_function() != 56) return 3;
  }
  if (S<int>::sink != 40) return 4;
  if (template_argument<int>() != 60 || function_argument<int>() != 64 || SA<int>().f() != 68 || generic_argument(1) != 72) return 5;
  if (nested_argument<int>() != 76 || twice<int>() != 80 || Member<int>().f() != 84 || Base<int>::f() != 22) return 6;
  if (Alias<int>::f() != 23 || default_argument<int>() != 24 || variable<int> != 100 || statics<int>() != 104 || constants<int>() != 27) return 7;
  for (int i = 1; i < 28; ++i) {
    int want = i == 22 || i == 23 || i == 24 || i == 27 ? 1 : 4;
    if (made[i] != want) return 10 + i;
  }
}
