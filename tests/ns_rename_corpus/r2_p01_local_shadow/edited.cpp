// RENAME llvm -> mason
namespace mason { constexpr int x = 2; }
constexpr int x = 1;
namespace mason { constexpr int f() { int x = 3; return x; } constexpr int g() { return x; } }
static_assert(mason::g() == 1 && mason::f() == 3);
