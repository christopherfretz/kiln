// [class.temporary]/6, -Wdangling: a braced element of a parenthesized array
// initializer extends the temporary it binds, so nothing dangles. (clang 22
// extends it too, but warns: docs/status/deviations.md.) A written element
// does not extend.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ skip(clang): clang 22 warns about every element
//@ diag: 34:16 warning "temporary whose address is used as value of local variable 'e' will be destroyed at the end of the full-expression"
//@ diag: 35:17 warning "temporary whose address is used as value of local variable 'f' will be destroyed at the end of the full-expression"
struct Y {
  int v;
  Y(int v) : v(v) {}
  ~Y() {}
};
Y mk(int i);
struct Agg { const Y &r; };
struct Two { Agg a; int k; };
struct RefAgg { const Agg &a; int k; };
using RY = const Y &;
void f() {
  Agg a[]({mk(1)}, {mk(2)});
  Agg b[1][1]({{mk(1)}});
  Two c[1]({{mk(1)}, 2});
  static Agg d[1]({mk(1)});
  Agg h[2]({RY(mk(1))}, {RY{mk(2)}});
  RefAgg i[]({Agg{mk(1)}, 1});
  Agg j[1](true ? Agg{mk(1)} : Agg{mk(2)});
  Two k[1]({true ? Agg{mk(1)} : Agg{mk(2)}, 1});
}
void g() {
  Agg x[]({mk(1)}, {mk(2)});
  Agg e[2](Agg{mk(1)}, {mk(2)});
  Two f[1]({Agg{mk(1)}, 2});
}
