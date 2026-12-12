// EXPECT Fresh=1 fresh=1
// CLANG ok
namespace a::b { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace a { namespace b { template <class U> class Fresh {}; void fresh(int); } }
a::b::Fresh<int>* p;
