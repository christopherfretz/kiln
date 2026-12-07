// RENAME llvm -> mason
namespace mason { template<class T> constexpr int vt = 1; }
namespace mason { template<class T> extern const int vt; template<> constexpr int vt<int> = 2; }
namespace mason { static_assert(vt<int> == 1); }
