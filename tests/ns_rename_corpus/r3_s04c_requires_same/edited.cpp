// RENAME llvm -> mason
template<class T> concept C = sizeof(T) > 1;
namespace mason { template<class T> requires C<T> void f(T); }
namespace mason { template<class U> requires C<U> void f(U); }
