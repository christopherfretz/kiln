// RENAME llvm -> mason
template<class T> struct V { T t; };
template<class T> struct L { T t; };
namespace mason { template<class T> int f(V<T>&); }
namespace mason { template<class T> int f(L<T>&); }
