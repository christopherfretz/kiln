// [class.member.lookup], [class.pre]/2, [temp.local]/1, spec/ast.md §18.2,
// §18.7.2 (WP-5071): a using-declarator whose name class member lookup
// finds as a base's injected-class-name (`using M::B;` with `M` derived
// from `B`) is `how=injected`, with that base in `found`: kiln has no
// declaration for an injected-class-name apart from its class, so `found`
// is the base class (the specialization for a class template base), as
// for the other injected-class-name uses. An inheriting constructor
// declarator (`using M::M;`, [class.qual]/2) and a member found in a base
// are not injected.
//@ std: c++17
//@ written-refs: using-base-injected-class-name.refs
struct B {
  static int f() { return 0; }
};
struct M : B {};
struct D : M {
  using M::B;
  using M::f;
  B *p;
};

template <class Derived, class T> struct TO {};
struct Mid : TO<Mid, int> {};
struct X : Mid {
  using Mid::TO;
  TO *q;
};

struct E : M {
  using M::M;
};

template <class T> struct G : Mid {
  using Mid::TO;
};
G<int> g;
