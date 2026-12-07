// RENAME llvm -> mason
namespace mason { struct E { constexpr operator int() const { return 0; } }; }
namespace llvm { constexpr bool operator==(const mason::E&, const mason::E&) { return false; } }
struct W { mason::E m; constexpr bool operator==(const W&) const = default; };
static_assert(W{} == W{});
