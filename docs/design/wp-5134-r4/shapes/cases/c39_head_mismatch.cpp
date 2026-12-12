// EXPECT Fresh=1 fresh=2
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class U, class V> class Fresh {}; void fresh(long); }

