// RENAME llvm -> mason
namespace mason { template<class T> class ArrayRef; template<class T> class ArrayRef; void g(ArrayRef<int>*); }
namespace mason { template<class T> class ArrayRef { T* p; }; void g(ArrayRef<char>*); }
