// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { int a; }
namespace n { template <class T> struct O { struct I; }; }
template <class T> struct n::O<T>::I { template <class U> friend class Fresh; friend void fresh(int); };
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
