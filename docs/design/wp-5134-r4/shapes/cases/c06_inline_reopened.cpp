// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace n { inline namespace v1 { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; } }
namespace n { inline namespace v1 { template <class U> class Fresh {}; void fresh(int); } }
n::Fresh<int>* p;
