// RENAME llvm -> mason
template<class T> struct V { template<class U> struct R {}; };
namespace mason { template<class T> int f(typename V<T>::template R<int>); }
namespace mason { template<class T> int f(typename V<T>::template R<long>); }
