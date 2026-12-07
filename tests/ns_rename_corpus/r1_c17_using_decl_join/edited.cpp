// RENAME llvm -> mason
namespace mason { constexpr int g(long) { return 1; } }
namespace mason { constexpr int g(int) { return 2; } }
namespace client { using mason::g; constexpr int c = g(0); }
static_assert(client::c == 1);
