// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> struct O { template <class V> struct I; }; }
namespace n { int z; }
template <class T> template <class V> struct n::O<T>::I { template <class U> friend class Fresh; friend void fresh(int); };
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
