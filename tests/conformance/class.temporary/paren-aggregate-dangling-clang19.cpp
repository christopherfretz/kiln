// -Wdangling: clang 19 does not look into a parenthesized aggregate
// initialization, and neither does `-fclang-compat=19`.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang<22
struct Y {
  int v;
  Y(int v) : v(v) {}
  ~Y() {}
};
Y mk(int i);
struct Agg { const Y &r; };
struct Nest { Agg a; };
struct Two { Agg a; int k; };
struct Ds { int k; const Two &a = {{mk(7)}, 1}; };
void f() {
  Agg x1(mk(1));
  Nest x2(Agg{mk(1)});
  auto x3 = Agg(mk(1));
  const Agg &x4 = Agg(mk(1));
  Agg x5[1](Agg{mk(1)});
  Agg x6[1]({mk(1)});
  Ds x7 = Ds{1};
}
