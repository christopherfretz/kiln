// RENAME llvm -> mason
namespace mason { template<class T> struct P; template<class T> struct P<T*> { static constexpr int v = 2; }; }
namespace mason { template<class T> struct P; template<class T> struct P<T*> { static constexpr int v = 3; }; }
