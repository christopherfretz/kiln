// [class.dtor]/12, [basic.def.odr]/10: a pure virtual destructor is odr-used
// when it is invoked, here by the destructor of the derived class `D`, which
// calls `B::~B` (an undefined reference: its definition is in another
// unit), while `B`'s vtable is not emitted. The emission query answers
// Elsewhere(PureNoBody) for `B::~B` (spec/abi.md "Emission query", the USED
// contract).
// The IR is release-specific: pinned to clang 22 here and to clang 19 in its twin
// emission-pure-virtual-dtor-ir-19.cpp.
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
struct B { virtual ~B() = 0; };
struct D : B { ~D(); };
D::~D() {}
