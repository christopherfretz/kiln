// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; }
n::C2<int> c2; n::C1<int> c1;
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p; n::C1<long> d1;
