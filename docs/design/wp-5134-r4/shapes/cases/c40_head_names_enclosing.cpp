// EXPECT Fresh=2 fresh=1
// CLANG ok
namespace n { template <class T> class C { template <T v> friend struct Fresh; friend void fresh(int); }; }
namespace n { template <int v> struct Fresh {}; void fresh(int); }

