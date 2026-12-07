// RENAME llvm -> mason
namespace mason { struct R {}; }
constexpr int a1[] = {1}; constexpr int a2[] = {2, 2};
namespace mason { template<class T> constexpr const int* begin(const T&) { return a1; } template<class T> constexpr const int* end(const T&) { return a1 + 1; } }
namespace mason { template<class T> constexpr const int* begin(T&) { return a2; } template<class T> constexpr const int* end(T&) { return a2 + 2; } }
constexpr int probe() { mason::R r; int n = 0; for (int x : r) n += x; return n; }
static_assert(probe() == 1);
