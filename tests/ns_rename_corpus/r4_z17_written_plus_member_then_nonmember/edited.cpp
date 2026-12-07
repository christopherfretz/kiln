// RENAME llvm -> mason
namespace other { struct E { int v; constexpr int operator+(const E&) const { return 1; } }; }
namespace mason { constexpr int operator+(other::E&, other::E&) { return 2; } }
namespace mason { constexpr int g() { other::E a{1}, b{1}; return a + b; } static_assert(g() == 1); }
