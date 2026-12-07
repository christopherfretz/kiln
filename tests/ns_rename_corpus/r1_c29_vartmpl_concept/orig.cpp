// RENAME llvm -> mason
namespace mason { template<class T> constexpr int vt = 1; template<class T> concept Cc = true; }
namespace llvm { template<class T> constexpr int vt = 2; template<class T> concept Cc = false; }
