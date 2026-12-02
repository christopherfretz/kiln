// The clang 19 twin of emission-pure-virtual-qualified-call-ir.cpp (same program; the IR differs between the releases).
// [basic.def.odr]/10, [class.abstract]/2: a pure virtual function is
// odr-used only when named by a qualified-id: `B::f()` references the
// symbol of `B::f` (defined in another unit), the virtual call `b->f()`
// does not. The emission query answers Elsewhere(PureNoBody) for `B::f`
// (spec/abi.md "Emission query", the USED contract).
//@ std: c++20
//@ expect: ir
//@ requires: clang<22
struct B { virtual void f() = 0; };
struct D : B { void f() override; };
void D::f() { B::f(); }
void g(B* b) { b->f(); }
