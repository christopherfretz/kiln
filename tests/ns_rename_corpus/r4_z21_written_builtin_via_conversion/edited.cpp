// RENAME llvm -> mason
namespace other { struct E { int v; constexpr operator int() const { return v; } }; }
namespace mason { constexpr bool operator==(other::E, other::E) { return false; } }
namespace mason { static_assert(other::E{1} == other::E{1}); }
