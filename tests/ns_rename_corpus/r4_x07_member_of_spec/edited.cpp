// RENAME llvm -> mason
template<class T> struct O { struct I {}; };
namespace mason { int f(O<int>::I); }
namespace mason { int f(O<long>::I); }
