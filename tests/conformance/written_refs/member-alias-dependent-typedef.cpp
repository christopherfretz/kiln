// [temp.mem], [temp.alias]/2. A member alias key includes type lookups made
// while instantiating the member declaration in its enclosing class.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-alias-dependent-typedef.refs

struct Fallback {
  using pointer = char *;
};
struct Traits : Fallback {
#ifdef PROOF
  using pointer = int *;
#endif
};
struct Other {
  using pointer = long *;
};

template<class A> struct Node {
  using AT = A;
  template<class T> using Pointer = typename AT::pointer;
  Pointer<int> p;
};
template<class A> struct Chained {
  using First = A;
  typedef First AT;
  template<class T> using Pointer = typename AT::pointer;
  Pointer<int> p;
};
template<class A> struct Base : A {};
template<class A> struct FromBase : Base<A> {
  using AT = Base<A>;
  template<class T> using Pointer = typename AT::pointer;
  Pointer<int> p;
};
template<class A> struct Direct {
  template<class T> using Pointer = typename A::pointer;
  Pointer<int> p;
};
template<class A> struct FromTemplate {
  template<class T> using Pointer = typename Base<A>::pointer;
  Pointer<int> p;
};
template<class A> struct FromDecltype {
  template<class T> using Pointer = typename decltype(A())::pointer;
  Pointer<int> p;
};

Node<Traits> obj;
Chained<Traits> chain;
FromBase<Traits> base;
Node<Other> other;
using Late = Node<Traits>::Pointer<long>;
Direct<Traits> direct;
Direct<Other> direct_other;
FromTemplate<Traits> from_template;
FromDecltype<Traits> from_decltype;
using DirectLate = Direct<Traits>::Pointer<long>;
#ifdef PROOF
using Expected = int *;
#else
using Expected = char *;
#endif
static_assert(__is_same(decltype(obj.p), Expected));
static_assert(__is_same(decltype(chain.p), Expected));
static_assert(__is_same(decltype(base.p), Expected));
static_assert(__is_same(Late, Expected));
static_assert(__is_same(decltype(other.p), long *));
static_assert(__is_same(decltype(direct.p), Expected));
static_assert(__is_same(decltype(direct_other.p), long *));
static_assert(__is_same(decltype(from_template.p), Expected));
static_assert(__is_same(decltype(from_decltype.p), Expected));
static_assert(__is_same(DirectLate, Expected));
