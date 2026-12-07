// RENAME llvm -> mason
template<class T> struct V {};
namespace mason { template<class T> int f(V<T>, int); }
namespace mason { template<class T> int f(V<T>, long); }
