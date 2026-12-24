// [expr.new]/9, [temp.inst]/4, spec/ast.md §5.8 "Position" (WP-6073): the
// initializer needs the default constructor beside its array new-expression,
// whose list has a value for each element: it is instantiated.
//@ expect: run
//@ std: c++20
//@ stdout: argument 25
//@ stdout: argument in argument 25
//@ stdout: member 25
//@ stdout: member from braces 25
//@ stdout: beside 25
//@ stdout: element 15
//@ stdout: evaluation 12
constexpr int line(int l = __builtin_LINE()) { return l; }
extern "C" int printf(const char *, ...);
// One class for each row: another row's use would hide a missing one.
template <int> struct S { int v; S() : v(5) {} S(int x) : v(x) {} };
#define FULL(N) new S<N>[line() < 1000 ? 2 : 2]{1, 2}
template <class T> int adopt(T *p, T last = T()) { return p[1].v * 10 + last.v; }
struct Argument { int r = adopt(FULL(0)); };
int argument(int r = adopt(FULL(1))) { return r; }
template <class T> struct Own { T *p; T last = T(); };
template <class T> struct Braces { T *p; T last = {}; };
struct Member { Own<S<2>> r{FULL(2)}; };
struct FromBraces { Braces<S<3>> r{FULL(3)}; };
struct Beside { int r = (FULL(4))[1].v * 10 + S<4>().v; };
struct Element { S<5> *p = new S<5>[line() < 1000 ? 2 : 2]{1, S<5>()}; };
// Two elements in constant evaluation, four in the generated code.
struct Evaluation {
  S<6> *p = new S<6>[line() > 0 && __builtin_is_constant_evaluated() ? 2 : 4]{1, 2};
};
int main() {
  printf("argument %d\n", Argument{}.r);
  printf("argument in argument %d\n", argument());
  Member m{};
  printf("member %d\n", m.r.p[1].v * 10 + m.r.last.v);
  FromBraces b{};
  printf("member from braces %d\n", b.r.p[1].v * 10 + b.r.last.v);
  printf("beside %d\n", Beside{}.r);
  Element e{};
  printf("element %d\n", e.p[0].v * 10 + e.p[1].v);
  Evaluation v{};
  printf("evaluation %d\n", v.p[0].v * 10 + v.p[1].v);
}
