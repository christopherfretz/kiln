// RENAME llvm -> mason
namespace other { struct E { int v; bool operator==(const E&) const = default; }; }
namespace mason { struct Q {}; bool operator==(Q, Q); }
namespace mason { struct W { other::E m; bool operator==(const W&) const = default; }; bool use(const W& a) { return a == a; } }
