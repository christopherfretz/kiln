// RENAME llvm -> mason
struct S { int a; long b; int m(); };
namespace mason { int f(int (S::*)()); }
namespace mason { int f(int S::*); }
