// RENAME llvm -> mason
namespace other { struct E { int v; constexpr bool operator==(const E&) const { return true; } }; }
namespace mason { constexpr bool operator==(const other::E&, const other::E&) = delete; }
namespace mason { struct W { other::E m; constexpr bool operator==(const W&) const = default; }; static_assert(W{} == W{}); }
