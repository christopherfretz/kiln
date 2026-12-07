// RENAME llvm -> mason
namespace mason { struct R {}; }
constexpr int a1[] = {1}; constexpr int a2[] = {2, 2};
namespace mason { constexpr const int* begin(const R&) { return a1; } constexpr const int* end(const R&) { return a1 + 1; } }
namespace mason { constexpr const int* begin(mason::R&) { return a2; } constexpr const int* end(mason::R&) { return a2 + 2; } }
template<class T> constexpr int sum() { T r; int n = 0; for (int x : r) n += x; return n; }
static_assert(sum<mason::R>() == 1);
