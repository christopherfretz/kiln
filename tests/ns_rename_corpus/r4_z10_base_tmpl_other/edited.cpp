// RENAME llvm -> mason
namespace other { template<class T> struct B {}; }
namespace mason { int m; }
namespace mason { struct W : other::B<int> {}; }
