// The written-reference table (spec/ast.md §18.16.9), a destructor name `~B` whose
// `B` the definition found through a using-declaration in the namespace of its
// qualifier (WP-6274): the row keeps `def-only=`, what the definition found and
// proves nothing with, and gets no routes from the class `B` as if it named a
// member of it. A typedef and an alias template beside it.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ skip(clang): clang does not fall back to the definition's qualifier of a destructor name (docs/status/deviations.md)
//@ written-refs: def-only-destructor-using-declaration.refs
struct B {};
template <class> struct W {};
namespace A {
using ::B;
using ::W;
using D = ::B;
template <class X> using V = ::W<X>;
inline namespace I { struct IB {}; }
}
namespace U { inline namespace I { using ::B; } }
template <class T> auto arrow(T *p) -> decltype(p->A::B::~B());
template <class T> auto dot(T p) -> decltype(p.A::B::~B());
template <class T> auto in_inline(T *p) -> decltype(p->U::B::~B());
template <class T> auto of_inline(T *p) -> decltype(p->A::IB::~IB());
template <class T> auto type_def(T *p) -> decltype(p->A::D::~D());
template <class T> auto id(T *p) -> decltype(p->A::template W<int>::~W<int>());
template <class T> auto alias(T *p) -> decltype(p->A::template V<int>::~V<int>());
template <class T> auto global(T *p) -> decltype(p->::A::B::~B());
void f(B *b, W<int> *w, A::IB *i) {
  arrow(b);
  dot(*b);
  in_inline(b);
  of_inline(i);
  type_def(b);
  id(w);
  alias(w);
  global(b);
}
