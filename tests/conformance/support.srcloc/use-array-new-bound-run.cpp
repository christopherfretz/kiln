// [expr.new]/9, [dcl.init.aggr], spec/ast.md §5.8 "Position" (WP-5556):
// the bound of an array new-expression in a default member initializer
// holds a source location, so its list is built as for a runtime bound; a
// class without a default constructor, which has no filler, keeps the
// list of the bound where it is written.
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3
#include <cstdio>
#include <source_location>
constexpr int line(std::source_location s = std::source_location::current()) { return (int)s.line(); }
struct NoDefault {
  int v;
  constexpr NoDefault(int x) : v(x) {}
};
struct A { NoDefault *p = new NoDefault[line() < 50 ? 2 : 2]{1, 2}; };
struct B { NoDefault *p = new NoDefault[line() < 50 ? 1 : 1]{3}; };
#line 100
int main() {
  A a{};
  B b{};
  std::printf("%d %d %d\n", a.p[0].v, a.p[1].v, b.p[0].v);
}
