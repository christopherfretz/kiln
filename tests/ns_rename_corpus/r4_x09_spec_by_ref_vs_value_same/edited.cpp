// RENAME llvm -> mason
template<class T> struct V {};
namespace mason { int f(V<int>); }
namespace mason { int f(V<int>*); }
