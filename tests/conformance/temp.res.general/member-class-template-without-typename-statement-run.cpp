// [temp.res.general]/4, [stmt.ambig]/1: at block scope `P<Q>::G (y);` and
// `P<Q>::G * y;` are expressions: without `typename` the name is no type, also
// where the primary template has a class template `G` with a constraint. With
// `typename` the same words declare a variable.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
struct N { int v; };
int got = 0;
int operator*(N n, int i) { return got = 10 * n.v + i; }
template <class O> struct P {
  template <class T> requires(sizeof(O) == 2) struct G { int v = 7; G(T) {} };
};
template <> struct P<Y> { static int G(int i) { return got = 100 + i; } };
template <class O> struct P<O *> { static inline N G{3}; };
template <class O> struct P<O &> { template <class T> static int G(T i) { return got = 200 + i; } };
int y = 2;
template <class Q> int call() { P<Q>::G (y); return got; }
template <class Q> int call_partial() { P<Q &>::G (y); return got; }
template <class Q> int product() { P<Q *>::G * y; return got; }
template <class Q> int declaration() { typename P<Q>::G z(y); return z.v; }
int main() {
  if (call<Y>() != 102 || call_partial<Y>() != 202 || product<Y>() != 32) return 1;
  return declaration<Z>() == 7 && y == 2 ? 0 : 2;
}
