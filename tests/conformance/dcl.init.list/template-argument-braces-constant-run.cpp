// [dcl.init.list]/3.9, [class.copy.elision]: the constant value of
// `rd({{C(1)}})` counts the same copies in a template as outside one. The
// initializer is not dependent, so the instantiation shares the pattern's
// tree, whose kept braces (spec/ast.md §21.2) are not a copy.
//@ expect: run
//@ std: c++20
struct C {
  int v;
  constexpr C(int x) : v(x) {}
  constexpr C(const C &o) : v(o.v + 1) {}
};
constexpr int rd(const C &c) { return c.v; }
constexpr int val(C c) { return c.v; }
constexpr int a = rd({{C(1)}}), b = val({{C(1)}});
template <class T> int f() { constexpr int d = rd({{C(1)}}); return d; }
template <class T> int g() { constexpr int d = val({{C(1)}}); return d; }
template <class T> int h() { return rd({{C(1)}}); }
template <class T> int k() { constexpr C c{{C(1)}}; return c.v; }
int main() {
  constexpr C c{{C(1)}};
  return f<int>() == a && g<int>() == b && h<int>() == rd({{C(1)}}) && k<int>() == c.v ? 0 : 1;
}
