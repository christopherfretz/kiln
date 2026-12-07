// RENAME llvm -> mason
template<int N> struct A {};
namespace mason { int f(A<1>); }
namespace llvm { int f(A<2>); }
