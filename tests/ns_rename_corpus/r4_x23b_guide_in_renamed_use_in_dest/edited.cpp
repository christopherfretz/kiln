// RENAME llvm -> mason
namespace mason { template<class T> struct S { constexpr S(T v) : t(v) {} T t; }; }
namespace mason { template<class T> struct S; S(int) -> S<long>; }
namespace mason { static_assert(sizeof(S(1).t) == sizeof(int)); }
