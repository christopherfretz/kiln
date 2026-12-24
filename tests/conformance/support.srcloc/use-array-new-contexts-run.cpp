// [expr.new]/9, [temp.inst]/4, spec/ast.md §5.8 "Position" (WP-6073): a use
// that leaves elements of the array new-expression out has their default
// constructor, whatever uses the initializer: a constant that sema
// evaluates, an aggregate initialization, an implicit, defaulted or
// inherited constructor, a statement expression or a lambda in another
// initializer. Each row has a class of its own.
//@ expect: run
//@ std: c++20
//@ stdout: constant 3 13
//@ stdout: aggregate 5 5 5 5
//@ stdout: constructor 5 5 5 5
//@ stdout: inherited 5
//@ stdout: statement 5 5
//@ stdout: lambda 5 5
//@ stdout: template 5 5 5 5
//@ stdout: left-out element 55 5 5
//@ stdout: argument 55
constexpr int line(int l = __builtin_LINE()) { return l; }
extern "C" int printf(const char *, ...);
template <int> struct S { int v; S() : v(5) {} S(int x) : v(x) {} };
#define NEW(N) new S<N>[line() < 2000 ? 2 : 4]{1, 2}
struct C { int v; constexpr C() : v(5) {} constexpr C(int x) : v(x) {} };
constexpr int sum(C *p, int n) {
  int r = 0;
  for (int i = 0; i < n; ++i) r += p[i].v;
  delete[] p;
  return r;
}
struct Constant { int r = sum(new C[line() < 2000 ? 2 : 4]{1, 2}, line() < 2000 ? 2 : 4); };
constexpr int small = Constant{}.r;
struct A1 { S<1> *p = NEW(1); };
struct A2 { S<2> *p = NEW(2); };
struct A3 { S<3> *p = NEW(3); };
struct A4 { S<4> *p = NEW(4); };
struct Omits { int a; A1 b; };
struct Empty { int a; A2 b{}; };
struct A5 { S<5> *p = NEW(5); A5 &self() { return *this; } };
struct A6 { S<6> *p = NEW(6);
#line 2000
  A6() = default;
  A6(int); };
#line 100
struct A7 { S<7> *p = NEW(7);
#line 2000
  A7() {} };
#line 100
struct A8 { S<8> *p = NEW(8); };
struct Int { int k; Int(int x) : k(x) {} };
struct Inherits : Int {
#line 2000
  using Int::Int;
#line 100
  S<9> *p = NEW(9);
};
struct A11 { S<11> *p = NEW(11); };
struct A12 { S<12> *p = NEW(12); };
S<13> *make(S<13> *p = new S<13>[line() < 1 ? 2 : 4]{1, 2}) { return p; }
struct A14 { S<14> *p = NEW(14); };
struct A15 { S<15> *p = NEW(15); };
struct A16 { S<16> *p = NEW(16); };
struct A17 { S<17> *p = NEW(17); };
struct Inner { S<18> v; S<18> *p = NEW(18); };
struct Outer { Inner *p = new Inner[line() < 2000 ? 2 : 4]{{1}, {2}}; };
// The elements written in a full list have initializers of their own.
struct Element { S<19> v; S<19> *p = NEW(19); };
struct Full { Element *p = new Element[line() < 2000 ? 2 : 2]{{1}, {2}}; };
// The default argument of the constructor, with a use and a list of its own.
template <int N> int value() { return N; }
struct Argument {
  int v;
  S<22> *p;
  Argument(int x, int) : v(x), p(nullptr) {}
  Argument(char c = value<5>(), S<22> *q = NEW(22)) : v(c), p(q) {}
};
struct Arguments { Argument *p = new Argument[line() < 2000 ? 2 : 4]{{1, 1}, {2, 2}}; };
#line 2000
constexpr int largeConstant = Constant{}.r;
template <class T> int variable = A14{}.p[3].v;
template <class T> int function() { return A15{}.p[3].v; }
template <class T> A16 returned() { return {}; }
template <class T> int array() { static A17 a[2] = {}; return a[1].p[3].v; }
struct Lambda { int r = [] { return A12{}.p[3].v; }(); };
int main() {
  printf("constant %d %d\n", small, largeConstant);
  printf("aggregate %d %d %d %d\n", A1{}.p[3].v, Omits{1}.b.p[3].v, Empty{1}.b.p[3].v,
         Empty(1).b.p[3].v);
  A3 all[2] = {};
  printf("constructor %d %d %d %d\n", all[1].p[3].v, A5{}.p[3].v, A6().p[3].v, A7().p[3].v);
  printf("inherited %d\n", Inherits(1).p[3].v);
#line 100
  struct Statement { int r = ({ make()[3].v; }); };
  struct StatementNew { S<20> *p = ({ new S<20>[line() < 1 ? 2 : 4]{1, 2}; }); };
#line 2000
  printf("statement %d %d\n", Statement{}.r, StatementNew{}.p[3].v);
#line 100
  struct Returned { S<21> *p = [] { return new S<21>[line() < 1 ? 2 : 4]{1, 2}; }(); };
#line 2000
  printf("lambda %d %d\n", Returned{}.p[3].v, Lambda{}.r);
  printf("template %d %d %d %d\n", variable<int>, function<int>(), returned<int>().p[3].v,
         array<int>());
  Outer o{};
  printf("left-out element %d%d %d %d\n", o.p[3].v.v, o.p[3].p[3].v, o.p[0].p[3].v,
         Full{}.p[1].p[3].v);
  Arguments a{};
  printf("argument %d%d\n", a.p[3].v, a.p[3].p[3].v);
}
