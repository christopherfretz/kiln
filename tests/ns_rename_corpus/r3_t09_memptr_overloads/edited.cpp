// RENAME llvm -> mason
struct S { int a; long b; };
namespace mason { int f(int S::*); }
namespace mason { int f(long S::*); }
