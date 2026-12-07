// RENAME llvm -> mason
namespace mason { template<class T> constexpr int f(T) { return 1; } }
namespace mason { template<class T> constexpr int f(T); template<> constexpr int f<int>(int) { return 2; } }
namespace mason { static_assert(f(1) == 1); }
