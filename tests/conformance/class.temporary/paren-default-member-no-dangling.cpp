// [class.temporary]/6, -Wdangling: a variable extends the temporary of a
// default member initializer: not diagnosed. (clang 22 extends the
// temporaries of `y1` to `y3` too, but warns: docs/status/deviations.md.)
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ skip(clang): clang 22 warns about `y1` to `y3`, `y5` to `y8` and `Db`
//@ diag: 27:25 warning "temporary whose address is used as value of local variable 'd' will be destroyed at the end of the full-expression"
struct Y { int v; Y(int v) : v(v) {} ~Y() {} };
Y mk(int i);
const Y *lbp(const Y &x [[clang::lifetimebound]]);
struct Agg { const Y &r; };
struct D { int k; const Y &r = mk(1); };
struct B { int k; Agg b = Agg{mk(7)}; };
template <class T> struct N { T c; };
struct S { int k; Agg s = Agg(mk(7)); };
struct Oa { Agg a; int k; };
using I2 = int[2];
struct Pi { const int *p; };
struct Opi { Pi a; int k; };
struct PtrY { const Y *p; };
struct Op { PtrY a; int k; };
struct Dm { int k; Agg a = Agg(mk(7)); };
template <class T> struct Nk { T c; int k = 0; };
struct Ds { int k; const Oa &a = {{mk(7)}, 1}; };
struct Db { Agg d = Agg(mk(7)); Agg b; };
struct Oo { Db d; int k; };
void silent() {
  D x1(1);
  B x2(1);
  B x3{1};
  B x4[]({1});
  S y1{1};
  S y2[]({1}, {2});
  N<S> y3{{1}};
  S y5 = y1.k ? S{1} : S{2};
  S y6[1](y1.k ? S{1} : S{2});
  auto y7 = [a = S{1}] {};
  auto y8 = [a = y1.k ? S{1} : S{2}] {};
}
// The walk that looks for default member initializers in a written braced
// temporary passes by its other elements, and a returned object extends
// nothing that clang would warn about.
void decay() { Opi x = Opi{{I2{1, 2}}, 1}; }
void bound() { Op x = Op{{lbp(mk(1))}, 1}; }
Nk<Dm> ret() { return Nk<Dm>{{1}}; }
void level() { Ds x = Ds{1}; }
void after() { Oo x = Oo{{.b = Agg(mk(1))}, 1}; }
