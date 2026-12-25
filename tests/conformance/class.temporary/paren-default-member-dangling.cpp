// [class.temporary]/6, -Wdangling: a default member initializer
// `Agg a = Agg(mk());` binds a temporary that dies with the
// full-expression unless the variable's own braces hold the member. The
// warning is at the initializer; clang 22 also gives it for the class alone.
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang>=22
//@ diag: 22:33 warning "temporary whose address is used as value of local variable 'a1' will be destroyed at the end of the full-expression"
//@ diag: 23:33 warning "temporary whose address is used as value of local variable 'a2' will be destroyed at the end of the full-expression"
//@ diag: 24:33 warning "temporary whose address is used as value of local variable 'a3' will be destroyed at the end of the full-expression"
//@ diag: 25:33 warning "temporary whose address is used as value of local variable 'a4' will be destroyed at the end of the full-expression"
//@ diag: 26:33 warning "temporary whose address is used as value of local variable 'a5' will be destroyed at the end of the full-expression"
//@ diag: 27:40 warning "temporary bound to local reference 'a6' will be destroyed at the end of the full-expression"
//@ diag: 28:33 warning "temporary whose address is used as value of local variable 'a7' will be destroyed at the end of the full-expression"
//@ diag: 29:33 warning "temporary whose address is used as value of local variable 'a8' will be destroyed at the end of the full-expression"
//@ diag: 30:33 warning "temporary whose address is used as value of local variable 'a9' will be destroyed at the end of the full-expression"
//@ diag: 31:35 warning "temporary whose address is used as value of local variable 'a10' will be destroyed at the end of the full-expression"
//@ diag: 32:35 warning "temporary whose address is used as value of local variable 'a11' will be destroyed at the end of the full-expression"
struct Y { int v; Y(int v) : v(v) {} ~Y() {} };
Y mk(int i);
struct Agg { const Y &r; };
struct C1 { int k; Agg a1 = Agg(mk(7)); };
struct C2 { int k; Agg a2 = Agg(mk(7)); };
struct C3 { int k; Agg a3 = Agg(mk(7)); };
struct C4 { int k; Agg a4 = Agg(mk(7)); };
struct C5 { int k; Agg a5 = Agg(mk(7)); };
struct C6 { int k; const Agg &a6 = Agg(mk(7)); };
struct C7 { int k; Agg a7 = Agg(mk(7)); };
struct C8 { int k; Agg a8 = Agg(mk(7)); };
struct C9 { int k; Agg a9 = Agg(mk(7)); };
struct C10 { int k; Agg a10 = Agg(mk(7)); };
struct C11 { int k; Agg a11 = Agg(mk(7)); };
template <class T> struct N { T c; int k = 0; };
void f() {
  C1 x1(1);
  N<C2> x3({1}, 2);
  N<C3> x4(C3{1});
  C4 x5[](C4{1});
  auto x6 = C5(1);
  C6 x7(1);
  static C7 x8(1);
  auto x9 = [a = C8(1)] {};
  N<C9> x10{C9{1}};
  auto x11 = N<C10>{{1}};
  N<C11> x12{C11(1)};
}
