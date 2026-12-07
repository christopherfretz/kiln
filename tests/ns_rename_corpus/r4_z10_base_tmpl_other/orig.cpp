// RENAME llvm -> mason
namespace other { template<class T> struct B {}; }
namespace mason { int m; }
namespace llvm { struct W : other::B<int> {}; }
