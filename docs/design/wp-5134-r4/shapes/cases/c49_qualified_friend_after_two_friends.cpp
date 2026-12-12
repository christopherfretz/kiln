// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class U> class Fresh {}; void fresh(int); }
template <class T> class Q { template <class U> friend class n::Fresh; friend void n::fresh(int); };
void n::fresh(int) {}
Q<int> q; n::C1<int> c1; n::C2<int> c2;
