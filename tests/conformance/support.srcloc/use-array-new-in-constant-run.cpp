// [expr.const]/10, [temp.inst]/3, /12, [expr.new]/23, spec/ast.md §5.8
// "Position" (WP-6073): a constant expression in a default argument or
// default member initializer that uses another one, whose list leaves
// elements out at this place. The evaluation gets their initializer built,
// in each kind of constant expression, also in a template that is only
// defined and in a discarded statement. A list that leaves none out gets
// none. A class without a default constructor is a failure in the immediate
// context of a deduction ([temp.deduct.general]/7) in a default argument;
// use-array-new-unread-member*-refused.cpp have the default member
// initializer.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang builds no initializer here; it refuses or crashes
//@ stdout: argument 5 5 5 1 1 2 5 1 31 16 1 5 1
//@ stdout: member 5 5 5 1 1 2 5 1 31 16 1 5 1
//@ stdout: argument template 5 5 5 1 1 2 5 1 31 16 1 5 1
//@ stdout: member template 5 5 5 1 1 2 5 1 31 16 1 5 1
//@ stdout: variable 5 5 5 5
//@ stdout: body 15 5
//@ stdout: deduction 0 1 2 1 0 2
//@ stdout: full 2 2 2 1
//@ stdout: places 2 2 5 5 2 2 5 5 7 7
//@ stdout: builtin 3
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
template <class T> struct Member { T v = T(5); };
template <class T> struct Argument {
  T v;
  constexpr Argument(T a = T(5)) : v(a) {}
};
struct No { int v; constexpr No(int a) : v(a) {} };
template <class T> struct Invalid { T v = T::nothing; };
typedef int Vector __attribute__((vector_size(16)));
#define BOUND line() < 1000 ? 2 : 4
#define GET { int r = p[i].v; delete[] p; return r; }
template <class C> struct Uses {
  C *p = new C[BOUND]{{1}, {2}};
  constexpr int get(int i) GET
};
struct InMember {
  Member<int> *p = new Member<int>[BOUND]{{1}, {2}};
  constexpr int get(int i) GET
};
struct NoMember {
  No *p = new No[BOUND]{{1}, {2}};
  constexpr int get(int i) GET
};
struct InvalidMember {
  Invalid<int> *p = new Invalid<int>[BOUND]{{1}, {2}};
  constexpr int get(int i) GET
};
constexpr int in_argument(int i, Argument<int> *p = new Argument<int>[BOUND]{{1}, {2}}) GET
template <class C> constexpr int read(int i, C *p = new C[BOUND]{{1}, {2}}) GET
struct Char { char c; };
template <int I> struct Value { static constexpr int v = I; };
consteval int now(int i) { return i; }
#define CONTEXTS(X, Y)                                                       \
  Char{X}.c, Value<Y>::v, (int)sizeof(char[X]),                              \
  [] { static_assert(X == 5); return 1; }(),                                 \
  [] { if constexpr (Y == 5) return 1; else return 2; }(),                   \
  [] { switch (5) { case X: return 2; default: return 3; } }(),              \
  [] { enum { e = Y }; return (int)e; }(),                                   \
  (int)requires { typename Value<X>; },                                      \
  [] { struct S { unsigned b : X; } s; s.b = ~0u; return (int)s.b; }(),      \
  [] { struct alignas(X == 5 ? 16 : 8) S {}; return (int)alignof(S); }(),    \
  [] { auto l = []() noexcept(X == 5) {}; return (int)noexcept(l()); }(),    \
  now(Y), (int)requires { Char{X}; }
struct List {
  int a[13];
  void print(const char *what) {
    printf("%s", what);
    for (int i : a) printf(" %d", i);
    printf("\n");
  }
};
#line 1500
#define X InMember{}.get(3)
#define Y in_argument(3)
List argument(List l = List{CONTEXTS(X, Y)}) { return l; }
struct MemberOf { List l = List{CONTEXTS(Y, X)}; };
template <class T> List argument_of(List l = List{CONTEXTS(X, Y)}) { return l; }
template <class T> struct MemberOfTemplate { List l = List{CONTEXTS(Y, X)}; };
#define VARIABLE(X) [] { constexpr int v = X; return v; }()
int variable(int a = VARIABLE(X)) { return a; }
struct Variable { int a = VARIABLE(Y); };
template <class T> int variable_of(int a = VARIABLE(X)) { return a; }
template <class T> struct VariableOf { int a = VARIABLE(Y); };
// In a template that is only defined, and in a discarded statement.
template <class T> int body() { return Value<X>::v + Char{Y}.c + VARIABLE(X); }
template <class T> int discarded() {
  if constexpr (sizeof(T) == 0) return Value<X>::v + Char{Y}.c;
  else return Value<Y>::v;
}
template <class T> int never() { return Value<X>::v + now(Y) + Char{Y}.c; }
template <class C> int requirement(int a = requires { typename Value<Uses<C>{}.get(3)>; }) {
  return a;
}
template <class C, int I = read<C>(3)> int overload(int) { return I == 5; }
template <class C> int overload(long) { return 2; }
template <class C> int again(int a = requires { Char{Uses<C>{}.get(3)}; }) { return a; }
#line 200
// Each list has an element for each place here: nothing is built.
int full(int a = Char{NoMember{}.get(1)}.c, int b = Value<Uses<Invalid<int>>{}.get(1)>::v,
         int c = now(Uses<No>{}.get(1)), int d = requires { Char{InvalidMember{}.get(1)}; }) {
  return printf("full %d %d %d %d\n", a, b, c, d);
}
// An immediate invocation takes the place of the use.
consteval int last(InMember m = {}, int n = BOUND) { return m.get(n - 1); }
int low_first(int a = last()) { return a; }
int high_first(int a = last()) { return a; }
struct LowFirst { int a = last(); };
struct HighFirst { int a = last(); };
int first[] = {low_first(), LowFirst{}.a};
#line 1600
int second[] = {high_first(), HighFirst{}.a};
int third[] = {low_first(), LowFirst{}.a};
#line 300
int fourth[] = {high_first(), HighFirst{}.a};
// Two places in one constant expression.
#line 999
int sum(int a = Value<Uses<Member<int>>{}.get(1) +
  Uses<Member<int>>{}.get(3)>::v, int b = Char{in_argument(3) +
  in_argument(1)}.c) { return a * 10 + b; }
// A builtin whose argument must be a constant.
#line 1700
int builtin(int a = __builtin_shufflevector((Vector){1, 2, 3, 4}, (Vector){5, 6, 7, 8},
                                            X - 3, 0, 1, 2)[0]) {
  return a;
}
#line 400
void used_low() { full(); }
#line 1800
int main() {
  argument().print("argument");
  MemberOf{}.l.print("member");
  argument_of<int>().print("argument template");
  MemberOfTemplate<int>{}.l.print("member template");
  printf("variable %d %d %d %d\n", variable(), Variable{}.a, variable_of<int>(),
         VariableOf<int>{}.a);
  printf("body %d %d\n", body<int>(), discarded<int>());
  printf("deduction %d %d %d %d %d %d\n", requirement<No>(), requirement<Member<int>>(),
         overload<No>(0), overload<Member<int>>(0), again<No>(), overload<No>(0));
  used_low();
  printf("places %d %d %d %d %d %d %d %d %d %d\n", first[0], first[1], second[0], second[1],
         fourth[0], fourth[1], third[0], third[1], sum() / 10, sum() % 10);
  printf("builtin %d\n", builtin());
}
