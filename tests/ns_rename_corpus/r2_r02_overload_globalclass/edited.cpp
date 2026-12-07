// RENAME llvm -> mason
struct G {};
namespace mason { int f(const G&); }
namespace mason { int f(G&); }
