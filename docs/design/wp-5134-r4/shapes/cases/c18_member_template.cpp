// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { struct M { template <class T> struct In { template <class U> friend class Fresh; friend void fresh(int); }; }; }
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
