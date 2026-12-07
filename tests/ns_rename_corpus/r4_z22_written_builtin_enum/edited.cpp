// RENAME llvm -> mason
namespace other { enum class C { a, b }; }
namespace mason { constexpr bool operator<(other::C, other::C) { return false; } }
namespace mason { static_assert(other::C::a < other::C::b); }
