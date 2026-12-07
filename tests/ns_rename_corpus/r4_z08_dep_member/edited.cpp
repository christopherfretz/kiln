// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace mason { template<class T> int f(T t) { return t.size(); } }
