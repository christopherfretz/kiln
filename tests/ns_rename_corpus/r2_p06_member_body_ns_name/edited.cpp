// RENAME llvm -> mason
constexpr int w = 1;
namespace mason { constexpr int w = 2; }
namespace mason { struct Q { int m; constexpr int get() const { return w + m; } }; }
static_assert(mason::Q{0}.get() == 1);
