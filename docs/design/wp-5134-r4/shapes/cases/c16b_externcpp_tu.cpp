// EXPECT Fresh=1 fresh=1
// CLANG ok
extern "C++" { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
extern "C++" { template <class U> class Fresh {}; void fresh(int); }
Fresh<int>* p;
