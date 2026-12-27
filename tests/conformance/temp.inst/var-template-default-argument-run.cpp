//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC instantiates what a default argument or default member initializer outside a template names
// WP-5674: [temp.inst]/12: a default argument or default member initializer
// instantiates the variable template specializations it names where a call or
// a constructor uses it, not where it is written. g++ 14 and 16.1 instantiate
// at the declaration when it is not in a template.
#include "Inputs/var-template-use-place.h"
#define SUM(N) (M::m<T<N>>.id + M::i<T<N>>.id + M::b<T<N>>.id + d<T<N>>.id)
int argument(int n = SUM(1)) { return n; }
int unused = argument(0);
struct S { int x = SUM(2); S(int) : x(0) {} };
S object(1);
struct U { int member(int n = SUM(3)) { return n; } };
int unused_member = U().member(0);
int lambda_argument(int n = [](int k = SUM(4)) { return k; }(0)) { return n; }
int unused_lambda = lambda_argument();
// Used.
int used(int n = SUM(20)) { return n; }
struct D { int x = SUM(21); D() {} };
struct Agg { int x = SUM(22); };
template<class V> int used_template(int n = SUM(23)) { return n; }
template<class V> struct DT { int x = SUM(24); };
int outer(int n = used()) { return n; }
int with_lambda(int n = [] { return SUM(25); }()) { return n; }
int reference(T<26> &r = M::m<T<26>>, T<26> &s = d<T<26>>) { return r.id + s.id; }
template<class X> X M::m;
template<class X> X M::i = X();
[[gnu::destructor]] static void balanced() { for (int i = 0; i < 100; ++i) if (made[i] != gone[i]) _Exit(50); }
int main() {
  if (used() != 80 || outer() != 80 || D().x != 84 || Agg{}.x != 88 || used_template<int>() != 92 || DT<int>().x != 96) return 1;
  if (with_lambda() != 100 || reference() != 52) return 2;
  for (int i = 1; i < 20; ++i) if (made[i]) return i;
  for (int i = 20; i < 26; ++i) if (made[i] != 4) return i;
  return made[26] == 2 ? 0 : 26;
}
