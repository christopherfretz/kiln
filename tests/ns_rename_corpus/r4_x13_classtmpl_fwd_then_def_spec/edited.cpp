// RENAME llvm -> mason
namespace mason { template<class T> struct S; template<> struct S<int> { int a; }; }
namespace mason { template<class T> struct S { T t; }; }
