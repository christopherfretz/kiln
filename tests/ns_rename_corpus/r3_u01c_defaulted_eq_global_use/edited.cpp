// RENAME llvm -> mason
namespace other { struct E { int v; constexpr operator int() const { return v; } }; }
namespace mason { bool operator==(other::E, other::E) = delete; }
namespace mason { struct W { other::E m; bool operator==(const W&) const = default; }; }
bool use(const mason::W& a) { return a.operator==(a); }
