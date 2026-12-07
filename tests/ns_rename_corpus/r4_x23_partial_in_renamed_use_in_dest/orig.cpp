// RENAME llvm -> mason
namespace mason { template<class T> struct S { T t; }; }
namespace llvm { template<class T> struct S; template<class T> struct S<T*> { char a[16]; }; }
namespace mason { static_assert(sizeof(S<int*>) == sizeof(int*)); }
