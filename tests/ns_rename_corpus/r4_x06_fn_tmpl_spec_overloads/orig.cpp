// RENAME llvm -> mason
template<class T> struct V {};
namespace mason { template<class T> int f(V<T>, int); }
namespace llvm { template<class T> int f(V<T>, long); }
