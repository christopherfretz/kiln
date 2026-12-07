// RENAME llvm -> mason
constexpr int w = 1;
namespace mason { constexpr int w = 2; }
namespace mason { constexpr int f() { int k = 0; return [=] { return w + k; }(); } }
static_assert(mason::f() == 1);
