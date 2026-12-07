// RENAME llvm -> mason
namespace other { struct E { int v; }; }
constexpr bool operator==(other::E, other::E) { return true; }
namespace mason { constexpr bool operator==(other::E, int) { return false; } }
namespace mason { struct W { other::E m; constexpr bool operator==(const W&) const = default; }; static_assert(W{} == W{}); }
