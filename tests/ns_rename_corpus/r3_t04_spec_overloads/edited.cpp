// RENAME llvm -> mason
template<class T> struct V { T t; };
namespace mason { int f(V<int>); }
namespace mason { int f(V<long>); }
