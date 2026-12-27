// The written-reference table (spec/ast.md §18.9.1), the names of a destructor
// name's qualifier that the object's class supplies (WP-5792): each
// specialization has rows for `N`, for the type-name after it and for the
// destroyed type, as the instantiation bound them (`HN::N`, `HN::N::B` twice).
// A first component found in the class as the same entity (`HB` in `HasHB`) has a
// row `how=member` without a route. The one component of `t->B1::~B1()` is not
// looked up again and has no row. clang 19 does not look the
// qualifier up in the class: spec-destructor-qualifier-object-class-cxx19.cpp.
//@ args: --target=x86_64-unknown-linux-gnu
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-object-class.refs
struct B2 {};
struct HN { struct N { using B = B2; using Only = B2; }; };
namespace Z { struct B1 {}; }
namespace N { using B = Z::B1; }
using Z::B1;
struct Has : Z::B1, B2, HN {};
struct Same : Z::B1 {};
template <class T> void destroy(T *t) { t->N::B::~B(); }
template <class T> void destroy_only(T *t) { t->N::Only::~Only(); }
template <class T> void destroy_same(T *t) { t->B1::~B1(); }
struct HB { using B = B2; };
struct HasHB : HB, B2 {};
template <class T> void destroy_same_in(T *t) { t->HB::B::~B(); }
template <class T> struct V {};
namespace N { template <class U> using TV = V<char>; }
struct HasTV : V<char>, V<int> { struct N { template <class U> using TV = V<int>; }; };
template <class T> void destroy_template_id(T *t) { t->N::template TV<T>::~TV<T>(); }
void f(Has *h, Same *s, HasHB *z, HasTV *v) {
  destroy(h);
  destroy_only(h);
  destroy_same(s);
  destroy_same_in(z);
  destroy_template_id(v);
}
