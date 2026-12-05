// WP-4572. Diagnose the missing object before converting an operand.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 24:22 error "call to non-static member function without an object argument"
//@ diag: 25:22 error "call to non-static member function without an object argument"
//@ diag: 26:22 error "call to non-static member function without an object argument"
//@ diag: 27:22 error "call to non-static member function without an object argument"
//@ diag: 28:24 error "call to non-static member function without an object argument"
//@ diag: 29:22 error "call to non-static member function without an object argument"
//@ diag: 30:22 error "call to non-static member function without an object argument"
//@ diag: 31:22 error "call to non-static member function without an object argument"
//@ diag: 32:26 error "call to non-static member function without an object argument"
//@ diag: 33:31 error "call to non-static member function without an object argument"
//@ diag: 34:36 error "call to non-static member function without an object argument"

struct P {
  int pf();
  int overload();
  int overload(int);
  int data;
};
int f(int);
void u1(decltype(!P::pf, 0));
void u2(decltype(-P::pf, 0));
void u3(decltype(~P::pf, 0));
void u4(decltype(*P::pf, 0));
void arg(decltype(f(P::pf)));
void ov1(decltype(P::overload, 0));
void ov2(decltype(P::overload));
void ov3(decltype(P::overload(0)));
int binary() { return P::pf + 1; }
int binary_over() { return P::overload + 1; }
int size_over() { return sizeof(P::overload); }

using Data = decltype(!P::data, 0);
using Address = decltype(&P::pf);
static_assert(__is_same(Data, int));
static_assert(__is_same(Address, int (P::*)()));
void take_member(int (P::*)(int));
void take_static(int (*)());
struct Mixed {
  static int f();
  int f(int);
};
void controls() {
  take_member(&P::overload);
  take_static(Mixed::f);
}
