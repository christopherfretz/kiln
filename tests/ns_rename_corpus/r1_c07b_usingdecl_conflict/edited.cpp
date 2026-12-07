// RENAME llvm -> mason
constexpr int q(int) { return 1; }
namespace mason { constexpr int q(int) { return 2; } }
namespace mason { using ::q; }
