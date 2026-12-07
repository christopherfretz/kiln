// RENAME llvm -> mason
namespace mason { template<class T> struct X { T v; }; }
namespace mason { template<class T> struct X; X(int) -> X<long>; }
static_assert(sizeof(mason::X{1}.v) == sizeof(int));
