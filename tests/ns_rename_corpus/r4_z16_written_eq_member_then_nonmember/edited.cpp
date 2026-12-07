// RENAME llvm -> mason
namespace other { struct E { int v; constexpr bool operator==(const E&) const { return true; } }; }
namespace mason { constexpr bool operator==(other::E&, other::E&) { return false; } }
namespace mason { constexpr bool g() { other::E a{1}, b{1}; return a == b; } static_assert(g()); }
