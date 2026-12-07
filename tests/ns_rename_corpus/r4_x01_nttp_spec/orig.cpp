// RENAME llvm -> mason
namespace mason { template<int N> struct A {}; int f(A<1>); }
namespace llvm { template<int N> struct A; int f(A<2>); }
