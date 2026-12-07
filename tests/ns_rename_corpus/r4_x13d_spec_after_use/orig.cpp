// RENAME llvm -> mason
namespace llvm { template<class T> struct S { T t; }; static_assert(sizeof(S<int>) == sizeof(int)); }
namespace mason { template<class T> struct S; template<> struct S<int> { char a[8]; }; }
