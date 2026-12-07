// RENAME llvm -> mason
struct A { struct X {}; }; struct B { struct X {}; };
namespace mason { int f(A::X); }
namespace mason { int f(B::X); }
