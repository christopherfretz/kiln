// spec-destructor-qualifier-object-class.cpp at -fclang-compat=19 (WP-5792):
// the same rows.
//@ args: --target=x86_64-unknown-linux-gnu -fclang-compat=19
//@ skip(clang): clang 19 does not look up the qualifier of a destructor name in the object's class
//@ written-refs: spec-destructor-qualifier-object-class-cxx19.refs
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
