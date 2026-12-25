// [class.temporary]/6, -Wdangling: a temporary that an element of a
// class's parenthesized expression-list binds dies with the
// full-expression, and clang 22 says so.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ args: -Wno-unused-value
//@ diag: 50:10 warning "temporary whose address is used as value of local variable 'x1' will be destroyed at the end of the full-expression"
//@ diag: 51:10 warning "temporary whose address is used as value of local variable 'x2' will be destroyed at the end of the full-expression"
//@ diag: 52:13 warning "temporary whose address is used as value of local variable 'x3' will be destroyed at the end of the full-expression"
//@ diag: 53:15 warning "temporary whose address is used as value of local variable 'x4' will be destroyed at the end of the full-expression"
//@ diag: 54:17 warning "temporary whose address is used as value of local variable 'x5' will be destroyed at the end of the full-expression"
//@ diag: 55:23 warning "temporary bound to local reference 'x6' will be destroyed at the end of the full-expression"
//@ diag: 56:17 warning "temporary whose address is used as value of local variable 'x7' will be destroyed at the end of the full-expression"
//@ diag: 57:17 warning "temporary whose address is used as value of local variable 'x8' will be destroyed at the end of the full-expression"
//@ diag: 58:23 warning "temporary whose address is used as value of local variable 'x9' will be destroyed at the end of the full-expression"
//@ diag: 59:16 warning "temporary whose address is used as value of member of local variable 'x10' will be destroyed at the end of the full-expression"
//@ diag: 60:16 warning "temporary whose address is used as value of local variable 'x11' will be destroyed at the end of the full-expression"
//@ diag: 61:11 warning "temporary whose address is used as value of local variable 'x12' will be destroyed at the end of the full-expression"
//@ diag: 62:19 warning "temporary whose address is used as value of local variable 'x13' will be destroyed at the end of the full-expression"
//@ diag: 62:15 note "captured via initialization of lambda capture 'a'"
//@ diag: 63:20 warning "temporary whose address is used as value of local variable 'x14' will be destroyed at the end of the full-expression"
//@ diag: 63:16 note "captured by reference via initialization of lambda capture 'a'"
//@ diag: 64:23 warning "temporary whose address is used as value of local variable 'x15' will be destroyed at the end of the full-expression"
//@ diag: 64:36 warning "temporary whose address is used as value of local variable 'x15' will be destroyed at the end of the full-expression"
//@ diag: 65:20 warning "temporary whose address is used as value of local variable 'x16' will be destroyed at the end of the full-expression"
//@ diag: 66:20 warning "temporary whose address is used as value of local variable 'x17' will be destroyed at the end of the full-expression"
//@ diag: 67:22 warning "temporary bound to reference member of allocated object will be destroyed at the end of the full-expression"
//@ diag: 69:8 warning "temporary whose address is used as value of local variable 'g1' will be destroyed at the end of the full-expression"
//@ diag: 70:15 warning "temporary whose address is used as value of local variable 'g2' will be destroyed at the end of the full-expression"
//@ diag: 71:31 warning "reference member 'a' binds to a temporary object whose lifetime is shorter than the lifetime of the constructed object"
//@ diag: 71:18 note "reference member declared here"
//@ diag: 72:24 warning "returning address of local temporary object"
//@ diag: 73:38 warning "temporary whose address is used as value of local variable 'x' will be destroyed at the end of the full-expression"
//@ diag: 74:15 note "in instantiation of function template specialization 'tmpl<Agg>' requested here"
struct Y {
  int v;
  Y(int v) : v(v) {}
  ~Y() {}
};
Y mk(int i);
struct Agg { const Y &r; };
struct Two { const Y &r; int k; };
struct Rvalue { Y &&r; };
struct Nest { Agg a; };
struct Ref { const Agg &a; };
struct D { int k; const Y &r = mk(1); };
void early() {
  Agg x1(mk(1));
  Two x2(mk(1), 2);
  Rvalue x3(mk(1));
  Nest x4(Agg{mk(1)});
  auto x5 = Agg(mk(1));
  const Agg &x6 = Agg(mk(1));
  Agg x7[1](Agg{mk(1)});
  static Agg x8(mk(1));
  thread_local Agg x9(mk(1));
  Nest x10{Agg(mk(1))};
  Nest x11(Agg(mk(1)));
  Ref x12(Agg{mk(1)});
  auto x13 = [a = Agg(mk(1))] {};
  auto x14 = [&a = static_cast<const Agg &>(Agg(mk(1)))] {};
  Nest x15(true ? Agg{mk(1)} : Agg{mk(2)});
  Nest x16((0, Agg{mk(1)}));
  Nest x17[1]({Agg{mk(1)}});
  Agg *x18 = new Agg(mk(1));
}
Agg g1(mk(1));
Agg g2[1](Agg{mk(1)});
struct Mem { Agg a; Mem() : a(mk(1)) {} };
Agg ret() { return Agg(mk(1)); }
template <class T> void tmpl() { T x(mk(1)); }
template void tmpl<Agg>();
void silent() {
  Agg x1{mk(1)};
  Agg x2 = Agg{mk(1)};
  D x3(1);
  auto x4 = [a = Agg{mk(1)}] {};
  int x5 = Agg(mk(1)).r.v;
  Nest x6 = Nest{Agg(mk(1))};
  auto x7 = Nest{Agg(mk(1))};
  Nest x8[]{Nest{Agg(mk(1))}};
}
