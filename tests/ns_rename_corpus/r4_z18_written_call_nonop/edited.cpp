// RENAME llvm -> mason
namespace other { struct E { int v; }; }
constexpr int h(const other::E&) { return 1; }
namespace mason { constexpr int h(other::E&) { return 2; } }
namespace mason { constexpr int g() { other::E a{1}; return h(a); } static_assert(g() == 1); }
