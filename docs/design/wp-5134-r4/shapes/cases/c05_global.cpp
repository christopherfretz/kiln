// EXPECT Fresh=1 fresh=1
// CLANG ok
template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); };
namespace other { int x; }
template <class U> class Fresh {}; void fresh(int);
Fresh<int>* p;
