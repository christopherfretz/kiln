// EXPECT Fresh=2 fresh=2
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { inline namespace v1 { template <class U> class Fresh {}; void fresh(int); } }
n::Fresh<int>* p;
