// RENAME llvm -> mason
namespace other { struct E { int v; bool operator==(const E&) const = default; }; }
namespace mason { int m; }
namespace mason { struct W { other::E m; int i; bool operator==(const W&) const = default; }; bool use(const W& a) { return a == a; } }
