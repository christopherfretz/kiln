// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { int a; }
namespace n { template <class T> class C; }
template <class T> class n::C<T*> { template <class U> friend class Fresh; friend void fresh(int); };
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
