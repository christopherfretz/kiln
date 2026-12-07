// RENAME llvm -> mason
struct B {};
constexpr bool operator==(const B&, const B&) { return true; }
namespace mason { struct E : B {}; }
namespace mason { constexpr bool operator==(const mason::E&, const mason::E&) { return false; } }
struct W { mason::E m; constexpr bool operator==(const W&) const = default; };
static_assert(W{} == W{});
