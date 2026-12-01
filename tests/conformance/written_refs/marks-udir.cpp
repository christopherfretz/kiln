// The block-directive bit of lookup-time marks and the unit's
// using-directive index (spec/ast.md §18.16.3, §18.16.4, WP-3918): an entry
// looked up while a block-scope using-directive is visible
// ([namespace.udir]/2) prints `block-udir`; one under a namespace-scope
// directive does not. The index lists every using-directive in
// declaration order with the scope it is in.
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
