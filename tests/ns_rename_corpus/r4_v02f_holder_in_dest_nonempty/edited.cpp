// RENAME llvm -> mason
namespace other { struct E { int v; constexpr operator int() const { return v; } }; struct F {}; }
namespace mason { bool operator==(other::F, other::F); struct W { other::E m; bool operator==(const W&) const = default; }; bool use(const W& a) { return a.operator==(a); } }
namespace mason { bool operator==(other::E, other::E) = delete; }
namespace mason { bool use2(const W& a) { return a == a; } }
