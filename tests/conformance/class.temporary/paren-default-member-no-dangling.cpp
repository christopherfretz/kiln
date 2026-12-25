// [class.temporary]/6, -Wdangling: a variable extends the temporary of a
// default member initializer: not diagnosed. (clang 22 extends the
// temporaries of `y1` to `y3` too, but warns: docs/status/deviations.md.)
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ skip(clang): clang 22 warns about `y1` to `y3`
struct Y { int v; Y(int v) : v(v) {} ~Y() {} };
Y mk(int i);
struct Agg { const Y &r; };
struct D { int k; const Y &r = mk(1); };
struct B { int k; Agg b = Agg{mk(7)}; };
template <class T> struct N { T c; };
struct S { int k; Agg s = Agg(mk(7)); };
void silent() {
  D x1(1);
  B x2(1);
  B x3{1};
  B x4[]({1});
  S y1{1};
  S y2[]({1}, {2});
  N<S> y3{{1}};
}
