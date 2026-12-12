// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; template <class T> class C3 { template <class U> friend class Fresh; friend void fresh(int); }; }
n::C3<int> c3; n::C1<int> c1;
