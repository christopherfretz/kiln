// EXPECT Fresh=2 fresh=1
// CLANG ok
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { class Fresh {}; }

