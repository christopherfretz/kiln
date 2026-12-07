// RENAME llvm -> mason
namespace mason { template<class T> struct S { T t; }; }
namespace mason { template<class T> struct S; template<> struct S<int> { char a[8]; }; }
static_assert(sizeof(mason::S<int>) == sizeof(int));
