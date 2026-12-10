// [class.pre]/2, [temp.local]/1, [temp.local]/4, spec/ast.md §18.2, §18.7.2
// (WP-5069): a name class-scope lookup finds as the injected-class-name of a
// base class or base specialization records that base in `found` (kiln has
// no declaration for an injected-class-name apart from its class, so `found`
// is the class, the entity too when the name denotes it). A tooling client
// then sees a class-scope find, never a namespace-scope name: `TO` below must
// stay `TO`, since `::legacy::TO` names the template.
//@ std: c++17
//@ written-refs: injected-base-found.refs
namespace legacy {
template <class D, class T> class TO {
 protected:
  static int f() { return 0; }

 public:
  TO() {}
  TO(int) {}
  struct In {};
};
struct B {
  static int g() { return 1; }
};
} // namespace legacy
using namespace legacy;

// The forms: a friend, a using-declaration's nested-name-specifier, a
// member type, a nested-name-specifier and a type in a member function
// body, a template-id (the base's injected-class-name used as the template
// name, [temp.local]/1), a mem-initializer, a base-specifier and a nested
// class's member.
class C final : protected TO<C, short> {
  friend TO;

 public:
  using TO::f;
  TO *p;
  TO::In in;
  TO<int, int> *q;
  C() : TO() {}
  C(int) : TO<C, short>(1) {}
  int g() {
    TO x;
    (void)x;
    return TO::f() + sizeof(TO);
  }
  struct Nested : TO {};
  struct Inner {
    TO *ip;
  };
};

// Qualified by the derived class.
struct Pub : TO<Pub, short> {};
Pub::TO *pq;
Pub::TO::In *pqi;

// A non-template base.
struct D : legacy::B {
  B *b;
  int h() { return B::g(); }
};
D::B *db;

// A class template deriving from a non-dependent base specialization.
template <class T> struct X : TO<X<int>, int> {
  TO *t;
  int k() { return TO::f(); }
};
X<int> xi;

// Class-key friends and other elaborated uses: lookup of `TO` in `friend
// class TO;` searches the class scopes only ([dcl.type.elab]/4) and finds
// the base's injected-class-name ([class.pre]/2), a type-name there
// ([temp.local]/1), so `::legacy::TO` would name the template. With a
// template argument list, the same injected-class-name is the template's
// name. A class's own name is `how=injected` with no `found`.
struct K : TO<K, short> {
  friend class TO;
  friend class TO<K, short>;
  friend class TO<int, int>;
  friend class K::TO;
  friend struct TO<K, short>::In;
  class TO *km;
  friend class K;
};
struct M : B {
  friend class B;
  friend struct M::B;
  struct B *mb;
};
template <class T> struct Z : TO<Z<int>, short> {
  friend class TO;
};
Z<int> zi;

// Unchanged: a dependent base is not searched ([temp.dep.type]/6), a
// member named like the base hides its injected-class-name, a class's own
// injected-class-name records no `found`, and the second `TO` of an
// inheriting constructor's using-declarator names the constructors.
template <class T> struct Y : TO<T, int> {
  typename Y::TO *t;
  friend class TO<T, int>;
};
struct S : TO<S, int> {
  using TO = int;
  TO v;
  S *self;
};
struct I : TO<I, int> {
  using TO::TO;
};
I ii(1);

// Two base specializations of one template: the name used as a template
// name is the template, not ambiguous ([temp.local]/4); `found` is the
// first base lookup found.
struct E : TO<E, int>, TO<E, short> {
  TO<E, long> *e;
};

// Namespace-scope uses of the template: unchanged.
TO<C, short> *r;
legacy::TO<D, int> *r2;
class TO<K, short> *r3;
struct B *r4;

int main() { return C::f(); }
