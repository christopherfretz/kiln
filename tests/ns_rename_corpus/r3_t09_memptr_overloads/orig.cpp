// RENAME llvm -> mason
struct S { int a; long b; };
namespace mason { int f(int S::*); }
namespace llvm { int f(long S::*); }
