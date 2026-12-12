// EXPECT Fresh=3 fresh=3
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace m { template <class U> class Fresh {}; void fresh(int); }
template <class U> class Fresh {}; void fresh(int);

