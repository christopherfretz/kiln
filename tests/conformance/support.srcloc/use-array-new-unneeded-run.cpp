// [expr.new]/9, [temp.inst]/4, [temp.inst]/14, spec/ast.md §5.8 "Position"
// (WP-6073): what only the default constructor of an array new-expression
// needs is not instantiated where the list has a value for each element,
// whatever kind of constructor it is and wherever the initializer is used.
//@ expect: run
//@ std: c++20
//@ stdout: constexpr 12
//@ stdout: class template 12
//@ stdout: function template 12
//@ stdout: constructor template 12
//@ stdout: variable template 12
//@ stdout: sizeof 4
//@ stdout: decltype 3
//@ stdout: requires 1 1
//@ stdout: nested 12
//@ stdout: base 12
//@ stdout: default argument 12
//@ stdout: exception specification 12
//@ stdout: inherited 12
//@ stdout: member initializer 12
constexpr int line(int l = __builtin_LINE()) { return l; }
extern "C" int printf(const char *, ...);
struct Never {
  int v;
  template <class T = int> Never() : v(5) { static_assert(sizeof(T) < 0); }
  Never(int x) : v(x) {}
};
struct Constexpr {
  int v;
  template <class T = int> constexpr Constexpr() : v(5) { static_assert(sizeof(T) < 0); }
  constexpr Constexpr(int x) : v(x) {}
};
#define BOUND line() < 2000 ? 2 : 2
template <class T> int two(T *p) { return p[0].v * 10 + p[1].v; }
struct A { Never *p = new Never[BOUND]{1, 2}; };
struct ConstexprA { Constexpr *p = new Constexpr[BOUND]{1, 2}; };
template <class T> struct Class { Constexpr *p = new Constexpr[BOUND]{1, 2}; };
template <class T> int function(T, Never *p = new Never[BOUND]{1, 2}) { return two(p); }
struct Constructor {
  Never *p;
  template <class T> Constructor(T, Never *q = new Never[BOUND]{1, 2}) : p(q) {}
};
template <class T> int variable = two(A{}.p);
int argument(Never *p = new Never[BOUND]{1, 2}) { return two(p); }
template <class T> int size() { return sizeof(argument()); }
template <class T> int type() { decltype(argument()) r = 3; return r; }
template <class T> concept Valid = requires { argument(); };
template <class T> bool valid() { return requires { argument(); A{}; }; }
// The place of the use is the one of the outermost initializer.
struct Nested { int r = argument(); };

// The constructor itself is no template: what it needs is.
template <class T> struct Base {
  int v;
  Base() : v(T::nothing) {}
  Base(int x) : v(x) {}
};
struct Derived : Base<int> { Derived(int x) : Base(x) {} Derived() = default; };
struct Inherits : Base<int> { using Base::Base; };
template <class T> int nothing() { return T::nothing; }
struct Default {
  int v;
  Default(int x, int) : v(x) {}
  Default(char c = nothing<int>()) : v(c) {}
};
template <class T> struct Except {
  int v;
  Except() noexcept(T::nothing) : v(5) {}
  Except(int x) : v(x) {}
};
struct Aggregate { int v; int w = nothing<int>(); };
struct DerivedA { Derived *p = new Derived[BOUND]{1, 2}; };
struct DefaultA { Default *p = new Default[BOUND]{{1, 1}, {2, 2}}; };
struct ExceptA { Except<int> *p = new Except<int>[BOUND]{1, 2}; };
struct InheritsA { Inherits *p = new Inherits[BOUND]{Inherits(1), Inherits(2)}; };
struct AggregateA { Aggregate *p = new Aggregate[BOUND]{{1, 1}, {2, 2}}; };
int main() {
  printf("constexpr %d\n", two(ConstexprA{}.p));
  printf("class template %d\n", two(Class<int>{}.p));
  printf("function template %d\n", function(1));
  printf("constructor template %d\n", two(Constructor(1).p));
  printf("variable template %d\n", variable<int>);
  printf("sizeof %d\n", size<int>());
  printf("decltype %d\n", type<int>());
  printf("requires %d %d\n", Valid<int>, valid<int>());
  printf("nested %d\n", Nested{}.r);
  printf("base %d\n", two(DerivedA{}.p));
  printf("default argument %d\n", two(DefaultA{}.p));
  printf("exception specification %d\n", two(ExceptA{}.p));
  printf("inherited %d\n", two(InheritsA{}.p));
  printf("member initializer %d\n", two(AggregateA{}.p));
}
