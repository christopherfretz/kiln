// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class U> class Fresh; void fresh(int); }
template <class U> class n::Fresh {};
void n::fresh(int) {}
n::Fresh<int>* p;
