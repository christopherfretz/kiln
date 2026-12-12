// EXPECT Fresh=2 fresh=2
// CLANG ok
template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); };
namespace { template <class U> class Fresh {}; void fresh(int); }

