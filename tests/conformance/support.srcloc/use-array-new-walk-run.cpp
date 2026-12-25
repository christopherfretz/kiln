// [expr.new]/9, [temp.inst]/4, /5, [expr.context]/1, spec/ast.md §5.8
// "Position" (WP-6073): where the array new-expression of a default member
// initializer or default argument can stand, and what else it needs, when a
// use leaves elements out. Each row has a constructor or function of its
// own, which nothing else instantiates; `Bad`'s is ill-formed.
//@ expect: run
//@ std: c++20
//@ stdout: bound 2
//@ stdout: placement 2
//@ stdout: unevaluated 5 2
//@ stdout: nested default argument 5
//@ stdout: unevaluated in a template 2
//@ stdout: element in a template 2
//@ stdout: bound in a template 2
//@ stdout: placement in a template 2
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
template <int> struct B { int v; B() : v(5) {} B(int x) : v(x) {} };
struct Bad {
  int v;
  template <class T = int> Bad() : v(5) { static_assert(sizeof(T) < 0); }
  Bad(int x) : v(x) {}
};
template <int> int four() { return 4; }
inline void *operator new[](decltype(sizeof 0), void *p, int) noexcept { return p; }
alignas(16) inline char buffer[4096];
template <class T> void *place(T) { return buffer; }
#define BOUND line() < 1000 ? 2 : 4
#define NEW(T) new T[BOUND]{1, 2}
int second(B<0> *q = NEW(B<0>)) { return q[1].v; }
struct Bound { B<1> *p = new B<1>[second() + line() / 1000]{1, 2}; };
struct Placement { B<2> *p = new (place(NEW(B<3>)), 1) B<2>[BOUND]{1, 2}; };
struct Unevaluated { int s = sizeof(NEW(Bad)) + noexcept(NEW(Bad)); int *p = NEW(int); };
B<4> *argument(B<4> *p = NEW(B<4>)) { return p; }
struct Nested { B<4> *p = argument(); };
int bad(Bad *p = NEW(Bad)) { return p[1].v; }
template <class T> struct Element { B<5> *p = new B<5>[BOUND]{four<0>(), 2}; };
template <class T> struct InBound { B<6> *p = new B<6>[line() < 1000 ? 2 : four<1>()]{1, 2}; };
template <class T> struct InPlacement { B<7> *p = new (place(&four<2>), 1) B<7>[BOUND]{1, 2}; };
#line 2000
// The use leaves elements out, but does not build them.
template <class T> int operand() { decltype(bad()) r = 2; return r; }
int main() {
  printf("bound %d\n", Bound{}.p[1].v);
  printf("placement %d\n", Placement{}.p[1].v);
  Unevaluated u{};
  printf("unevaluated %d %d\n", u.s - (int)sizeof(void *) + 5, u.p[1]);
  printf("nested default argument %d\n", Nested{}.p[3].v);
  printf("unevaluated in a template %d\n", operand<int>());
  printf("element in a template %d\n", Element<int>{}.p[1].v);
  printf("bound in a template %d\n", InBound<int>{}.p[1].v);
  printf("placement in a template %d\n", InPlacement<int>{}.p[1].v);
}
