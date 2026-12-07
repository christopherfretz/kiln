// RENAME llvm -> mason
namespace mason { template<class T> struct S; S(const char*) -> S<long>; }
namespace mason { template<class T> struct S { S(T v) : t(v) {} T t; }; bool g() { S s("x"); return sizeof(s.t) == sizeof(const char*); } }
