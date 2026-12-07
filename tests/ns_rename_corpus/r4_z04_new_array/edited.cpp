// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace mason { void f() { delete[] new int[3]; } }
