// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace mason { template<class T> T* mk() { return new T(); } }
