// The block-directive bit of lookup-time marks and the unit's
// using-directive index (spec/ast.md §18.17.2 to §18.17.4, WP-3918): an
// entry looked up while a block-scope using-directive is visible
// ([namespace.udir]/2) prints `block-udir`; one under a namespace-scope
// directive does not. The index lists every using-directive written in
// the source in declaration order with the scope it is in; the copy an
// instantiation makes (in `t<int>`'s body) is not listed.
//@ written-refs: marks-udir.refs
//@ args: -fkiln-written-ref-marks
namespace m { int v; int w; }
namespace k { int u; }
using namespace k;
int x = u;
int g() {
  int before = m::v;
  {
    using namespace m;
    return v + w + before;
  }
}
int h() { return u; }
template <class T> T t() {
  using namespace m;
  return v;
}
int y = t<int>();
// An explicit specialization of a member ([temp.expl.spec]/1) is written
// source although its class is an implicit instantiation: its
// directives are listed and its declarations (`loc`, `q`) printed.
template <class T> struct X {
  void f();
  struct Y;
};
template <> void X<int>::f() {
  using namespace m;
  int loc = v;
  (void)loc;
}
template <> struct X<int>::Y {
  int q;
  int r = q;
  void g() {
    using namespace k;
    (void)u;
  }
};
