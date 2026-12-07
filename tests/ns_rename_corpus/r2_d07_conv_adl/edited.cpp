// RENAME llvm -> mason
namespace mason { struct S {}; }
constexpr int g(...) { return 1; }
namespace mason { struct C2 { constexpr C2(mason::S) {} }; constexpr int g(C2) { return 2; } }
constexpr int probe() { mason::S s; return g(s); }
static_assert(probe() == 1);
