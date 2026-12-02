// The clang 19 twin of emission-pure-virtual-dtor-ir.cpp (same program; the IR differs between the releases).
// [class.dtor]/12, [basic.def.odr]/10: a pure virtual destructor is odr-used
// when it is invoked, here by the destructor of the derived class `D`, which
// calls `B::~B` (an undefined reference: its definition is in another
// unit), while `B`'s vtable is not emitted. The emission query answers
// Elsewhere(PureNoBody) for `B::~B` (spec/abi.md "Emission query", the USED
// contract).
//@ std: c++20
//@ expect: ir
//@ requires: clang<22
struct B { virtual ~B() = 0; };
struct D : B { ~D(); };
D::~D() {}
