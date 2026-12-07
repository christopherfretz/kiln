// RENAME llvm -> mason
namespace mason { template<class T> struct Q { constexpr Q(T v) : t(v) {} T t; }; Q(int) -> Q<long>; }
namespace mason { template<class T> struct S { constexpr S(T v) : t(v) {} T t; }; static_assert(sizeof(S(1).t) == sizeof(int)); }
