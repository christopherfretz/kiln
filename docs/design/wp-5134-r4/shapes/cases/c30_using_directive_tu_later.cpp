// EXPECT Fresh=2 fresh=2
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
using namespace n;
template <class U> class Fresh {}; void fresh(int);

