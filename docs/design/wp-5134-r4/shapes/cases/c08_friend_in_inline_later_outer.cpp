// EXPECT Fresh=2 fresh=2
// CLANG ok
namespace n { inline namespace v1 { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; } }
namespace n { template <class U> class Fresh {}; void fresh(int); }

