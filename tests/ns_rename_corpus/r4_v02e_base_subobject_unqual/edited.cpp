// RENAME llvm -> mason
namespace other { struct E { int v; constexpr operator int() const { return v; } }; struct B : E {}; }
namespace mason { bool operator==(const other::B&, const other::B&) = delete; }
namespace mason { struct W : other::B { bool operator==(const W&) const = default; }; bool use(const W& a) { return a.operator==(a); } }
