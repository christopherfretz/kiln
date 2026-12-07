// RENAME llvm -> mason
namespace mason { template<int N> constexpr int h(int (&)[N + 1]) { return 1; } }
namespace mason { template<int M> constexpr int h(int (&)[M + 1]) { return 2; } }
