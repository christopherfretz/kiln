// RENAME llvm -> mason
template<class T> struct V { template<class U> struct R {}; };
namespace mason { int m; }
namespace mason { template<class T> int g(typename V<T>::template R<int>); }
