// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace llvm { template<class T> int f(T t) { return t.size(); } }
