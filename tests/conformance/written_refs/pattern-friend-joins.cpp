// The entity a first-declaration friend of a templated class keys
// (spec/ast.md §4.4, [temp.friend]/1, [namespace.memdef]/3): declarative
// names of it in any block of the namespace name the friend (f6), a second
// templated class's friend redeclares the first friend (c21), a
// non-templated class's friend is keyed like a namespace-scope declaration
// (c34), as is a specialization's friend instantiated from a friend linked
// to another (c47). Uses name the declaration lookup selected.
//@ written-refs: pattern-friend-joins.refs
namespace f6 { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace f6 { template <class U> class Fresh {}; void fresh(int); }
f6::Fresh<int>* p6; void g6() { f6::fresh(1); }

namespace c21 { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace c21 { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; }

namespace c34 { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace c34 { struct D { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace c34 { template <class U> class Fresh {}; void fresh(int); }
c34::Fresh<int>* p34;

namespace c47 { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace c47 { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; }
c47::C2<int> c2;
namespace c47 { template <class U> class Fresh {}; void fresh(int); }
c47::Fresh<int>* p47; void g47() { c47::fresh(1); }
