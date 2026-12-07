// RENAME llvm -> mason
namespace mason { struct S {}; constexpr bool operator==(S, S) { return true; } }
namespace mason { constexpr bool operator!=(mason::S, mason::S) { return true; } }
constexpr bool probe() { mason::S a, b; return a != b; }
static_assert(!probe());
