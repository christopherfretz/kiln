// [expr.new]/9, [temp.inst]/4, /5, [expr.const] (WP-6073): the list of an
// array new-expression leaves elements out where the initializer is written,
// but not at the use. A constant of the initializer itself has their
// constructor; one that is not constexpr is not instantiated. So has a
// constant in a template, a discarded statement or an unevaluated operand.
//@ expect: run
//@ std: c++20
//@ stdout: narrowed 13 3 3
//@ stdout: bound 13
//@ stdout: elsewhere 13 4 1 14 13
//@ stdout: not instantiated 12 12 12
constexpr int line(int l = __builtin_LINE()) { return l; }
extern "C" int printf(const char *, ...);
template <int> struct S {
  int v;
  constexpr S() : v(5) {}
  constexpr S(int x) : v(x) {}
};
template <int N> constexpr int sum(S<N> *p, int n) {
  int r = 0;
  for (int i = 0; i < n; ++i) r += p[i].v;
  delete[] p;
  return r;
}
#define BOUND line() < 100 ? 4 : 2
struct Four { char r{sum(new S<0>[BOUND]{1, 2}, 4)}; };
struct Both { char r{sum(new S<1>[BOUND]{1, 2}, BOUND)}; };
int argument(char r = {sum(new S<2>[BOUND]{1, 2}, BOUND)}) { return r; }
struct Bound { int r = sizeof(char[sum(new S<3>[BOUND]{1, 2}, 4)]); };
// Here the uses leave elements out, not the initializer.
#define LATER line() < 100 ? 2 : 4
#define SUM(N) struct Sum##N { int r = sum(new S<N>[LATER]{1, 2}, LATER); };
SUM(4) SUM(5) SUM(6) SUM(7) SUM(8)
#line 200
template <class T> int pattern() { char r{Sum4{}.r}; return r; }
int discarded() {
  if constexpr (sizeof(int) == 1) { char r{Sum5{}.r}; return r; }
  return 4;
}
struct Operand { int r = sizeof(char{Sum6{}.r}); };
template <class T> int generic() {
  return [](auto x) { char r{Sum7{}.r}; return r + x; }(1);
}
template <class T> struct Member { int f() { char r{Sum8{}.r}; return r; } };
#line 60
struct Never {
  int v;
  template <class T = int> Never() : v(5) { static_assert(sizeof(T) < 0); }
  Never(int x) : v(x) {}
};
template <class T> int two(T *p) { return p[0].v * 10 + p[1].v; }
struct A { Never *p = new Never[BOUND]{1, 2}; };
int function(Never *p = new Never[BOUND]{1, 2}) { return two(p); }
template <class T> struct Class { Never *p = new Never[BOUND]{1, 2}; };
#line 100
int main() {
  Both b{};
#line 40
  Four f{};
#line 100
  printf("narrowed %d %d %d\n", f.r, b.r, argument());
  printf("bound %d\n", Bound{}.r);
  printf("elsewhere %d %d %d %d %d\n", pattern<int>(), discarded(), Operand{}.r, generic<int>(),
         Member<int>{}.f());
  printf("not instantiated %d %d %d\n", two(A{}.p), function(), two(Class<int>{}.p));
}
