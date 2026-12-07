// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace llvm { template<class T> void f(T t) { g(t); } }
