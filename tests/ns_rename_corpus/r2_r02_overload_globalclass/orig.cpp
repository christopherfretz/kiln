// RENAME llvm -> mason
struct G {};
namespace mason { int f(const G&); }
namespace llvm { int f(G&); }
