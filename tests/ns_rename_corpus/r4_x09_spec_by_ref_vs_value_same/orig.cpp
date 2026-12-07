// RENAME llvm -> mason
template<class T> struct V {};
namespace mason { int f(V<int>); }
namespace llvm { int f(V<int>*); }
