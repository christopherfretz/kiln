// RENAME llvm -> mason
namespace other { struct E { int v; constexpr operator int() const { return v; } }; }
namespace mason { bool operator==(other::E, other::E) = delete; }
namespace llvm { struct W { other::E m; bool operator==(const W&) const = default; }; }
bool use(const llvm::W& a) { return a.operator==(a); }
