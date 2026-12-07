// RENAME llvm -> mason
struct A { struct X {}; }; struct B { struct X {}; };
namespace mason { int f(A::X); }
namespace llvm { int f(B::X); }
