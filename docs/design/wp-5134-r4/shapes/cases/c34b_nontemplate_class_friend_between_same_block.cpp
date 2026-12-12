// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); };
struct D { template <class U> friend class Fresh; friend void fresh(int); };
template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
