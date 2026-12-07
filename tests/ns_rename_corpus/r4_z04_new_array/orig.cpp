// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace llvm { void f() { delete[] new int[3]; } }
