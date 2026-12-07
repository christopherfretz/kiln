// RENAME llvm -> mason
namespace mason { struct E { constexpr operator int() const { return 0; } }; }
namespace mason { template<class T> constexpr bool operator==(const T&, const T&) { return false; } }
struct W { mason::E m; constexpr bool operator==(const W&) const = default; };
static_assert(W{} == W{});
