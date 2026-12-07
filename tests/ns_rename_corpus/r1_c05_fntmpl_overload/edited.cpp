// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } }
namespace mason { template<class T> constexpr int h(T*) { return 3; } }
constexpr int callh = mason::h((int*)nullptr);
static_assert(callh == 1);
