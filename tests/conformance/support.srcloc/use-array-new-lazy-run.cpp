// [temp.inst]/3, /12, [expr.new]/9, spec/ast.md §5.8 "Position" (WP-6073):
// a list has a value for each element at each use, so what only the
// initializer of an element that is left out instantiates is not
// instantiated: a default argument or default template argument of the
// default constructor, its exception specification, or the default member
// initializer of an aggregate. Each of them is ill-formed here. The element
// type is known where the initializer is written, or depends on a template
// parameter. A use that does leave an element out builds it.
//@ expect: run
//@ std: c++20
//@ stdout: Argument 2 2 2 2 2 2
//@ stdout: ConstexprArgument 2 2 2 2 2 2
//@ stdout: Member 2 2 2 2 2 2
//@ stdout: Base 2 2 2 2 2 2
//@ stdout: Constructor 2 2 2 2 2 2
//@ stdout: TemplateArgument 2 2 2 2 2 2
//@ stdout: Specification 2 2 2 2 2 2
//@ stdout: statement 2 2 2 2
//@ stdout: built 5 5 5
//@ stdout: noexcept 1 1
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) noexcept { return l; }
struct No { int x; constexpr No(int i) : x(i) {} };
template <class T> struct Argument {
  int v;
  Argument(int x, int) noexcept : v(x) {}
  Argument(T c = T()) : v(c.x) {}
};
template <class T> struct ConstexprArgument {
  int v;
  constexpr ConstexprArgument(int x, int) noexcept : v(x) {}
  constexpr ConstexprArgument(T c = T()) : v(c.x) {}
};
template <class T> struct Member { int v; int w = T::nothing; };
template <class T> struct Base { Member<T> m; int &v = m.v; };
template <class T> struct Constructor {
  int v;
  Constructor(int x, int) noexcept : v(x) {}
  template <class U = T> Constructor(int c = U::nothing) : v(c) {}
};
template <class T> struct TemplateArgument {
  int v;
  TemplateArgument(int x, int) noexcept : v(x) {}
  template <class U = T, int N = U::nothing> TemplateArgument(U * = nullptr) : v(N) {}
};
template <class T> struct Specification {
  int v;
  Specification(int x, int) noexcept : v(x) {}
  Specification() noexcept(T::nothing) : v(3) {}
};
inline void *operator new[](decltype(sizeof 0), void *p, int) noexcept { return p; }
alignas(16) inline char buffer[4096];
// Two elements where the initializer is written and at the uses.
#define BOUND line() < 1000 ? 2 : line() < 2000 ? 4 : 2
#define USES(C) \
  struct C##Uses { C<No> *p = new C<No>[BOUND]{{1, 1}, {2, 2}}; }; \
  int C##argument(C<No> *p = new C<No>[BOUND]{{1, 1}, {2, 2}}) { return p[1].v; }
template <template <class> class C, class T> struct Class {
  C<T> *p = new C<T>[BOUND]{{1, 1}, {2, 2}};
};
template <template <class> class C, class T>
int function(T, C<T> *p = new C<T>[BOUND]{{1, 1}, {2, 2}}) { return p[1].v; }
template <template <class> class C, class T> struct Quiet {
  C<T> *p = new (buffer, 1) C<T>[BOUND]{{1, 1}, {2, 2}};
};
USES(Argument)
USES(ConstexprArgument)
USES(Member)
USES(Base)
USES(Constructor)
USES(TemplateArgument)
USES(Specification)
template <template <class> class C, class T> int variable = Class<C, T>{}.p[1].v;
#line 1500
// Here the list would leave elements out, but this is no use.
template <template <class> class C, class T> struct Within { int r = function<C, T>(T(1)); };
// In a statement expression of a local class's member initializer.
#line 200
template <template <class> class C, class T> int statement() {
  struct Local { int r = ({ (new C<T>[BOUND]{{1, 1}, {2, 2}})[1].v; }); };
  struct Use { int r = ({ function<C, T>(T(1)); }); };
#line 2100
  return Local{}.r * 10 + Use{}.r;
}
// A use that leaves elements out builds them.
#line 300
template <class T> struct Pending {
  int v;
  Pending(int x, int) : v(x) {}
  Pending(T c = T(5)) : v(c) {}
};
struct Larger { Pending<char> *p = new Pending<char>[BOUND]{{1, 1}, {2, 2}}; };
// The constructor of the elements that no use leaves out may throw.
struct Throws { int v; Throws(int x) noexcept : v(x) {} Throws() : v(5) {} };
struct NoThrow { Throws *p = new (buffer, 1) Throws[BOUND]{1, 2}; };
// Its implicit exception specification would need `Member<int>::w`.
struct Implicit { Member<int> m; Implicit(int) noexcept : m{1, 1} {} Implicit() = default; };
struct NoSpecification { Implicit *p = new (buffer, 1) Implicit[BOUND]{1, 2}; };
#line 1600
int larger = Larger{}.p[3].v;
#define ROW(C) \
  printf(#C " %d %d %d %d %d %d\n", C##Uses{}.p[1].v, C##argument(), Class<C, No>{}.p[1].v, \
         function<C, No>(No(1)), Within<C, No>{}.r + !noexcept(Quiet<C, No>{}), variable<C, No>);
#line 2000
int main() {
  ROW(Argument)
  ROW(ConstexprArgument)
  ROW(Member)
  ROW(Base)
  ROW(Constructor)
  ROW(TemplateArgument)
  ROW(Specification)
  printf("statement %d %d %d %d\n", statement<Argument, No>() / 11, statement<Member, int>() / 11,
         statement<Constructor, int>() / 11, statement<TemplateArgument, int>() / 11);
#line 1600
  Larger f{};
  printf("built %d %d %d\n", larger, f.p[2].v, f.p[3].v);
#line 2200
  printf("noexcept %d %d\n", noexcept(NoThrow{}), noexcept(NoSpecification{}));
}
