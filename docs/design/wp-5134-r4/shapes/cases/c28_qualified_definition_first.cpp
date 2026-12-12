// EXPECT Fresh=ERR fresh=ERR
// CLANG err
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
template <class U> class n::Fresh {};

