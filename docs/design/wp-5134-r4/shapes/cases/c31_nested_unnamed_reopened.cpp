// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { namespace { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; } }
namespace n { namespace { template <class U> class Fresh {}; void fresh(int); } }
n::Fresh<int>* p;
