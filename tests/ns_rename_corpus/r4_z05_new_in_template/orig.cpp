// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace llvm { template<class T> T* mk() { return new T(); } }
