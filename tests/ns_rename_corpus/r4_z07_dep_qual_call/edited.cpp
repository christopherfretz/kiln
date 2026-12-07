// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace mason { template<class T> void f(T t) { T::g(t); } }
