// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace { template <class U> class Fresh {}; void fresh(int); }
Fresh<int>* p;
