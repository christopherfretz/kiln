// RENAME llvm -> mason
namespace std { template<class T> struct allocator {}; template<class T, class A = allocator<T>> struct vector {}; }
namespace mason { int f(const std::vector<int>&); }
namespace mason { int f(const std::vector<long>&); }
