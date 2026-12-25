// [class.temporary]/6, -Wdangling: `T{...}` in an arm of a conditional or in
// an init-capture extends the temporary of a parenthesized default member
// initializer only if no reference binds the object. Where one does, the
// temporary ends with the full-expression, and that is diagnosed. (clang 22
// warns here too, and again at the class: docs/status/deviations.md.)
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ skip(clang): clang 22 warns about each member two or three times
//@ diag: 19:31 warning "temporary whose address is used as value of local variable 'a' will be destroyed at the end of the full-expression"
//@ diag: 20:31 warning "temporary whose address is used as value of local variable 'b' will be destroyed at the end of the full-expression"
//@ diag: 21:31 warning "temporary whose address is used as value of local variable 'c' will be destroyed at the end of the full-expression"
//@ diag: 22:31 warning "temporary whose address is used as value of local variable 'd' will be destroyed at the end of the full-expression"
//@ diag: 23:31 warning "temporary whose address is used as value of local variable 'e' will be destroyed at the end of the full-expression"
struct Y { int v; Y(int v) : v(v) {} ~Y() {} };
Y mk(int i);
struct Agg { const Y &r; };
struct A { int k; Agg a = Agg(mk(1)); };
struct B { int k; Agg b = Agg(mk(1)); };
struct C { int k; Agg c = Agg(mk(1)); };
struct D { int k; Agg d = Agg(mk(1)); };
struct E { int k; Agg e = Agg(mk(1)); };
struct RefB { const B &r; int k; };
struct RefD { const D &r; int k; };
void f(bool c) {
  const A &v1 = c ? A{1} : A{2};
  RefB v2{c ? B{1} : B{2}, 1};
  auto v3 = [&z = static_cast<const C &>(C{1})] {};
  auto v4 = [z = RefD{D{1}, 1}] {};
  const auto &v5 = [z = E{1}] {};
}
