// The rows (spec/ast.md §18.9.1) of the qualifier of `s->N::B::m()` on an array whose
// element class the access is the first to instantiate. Each specialization has rows for
// what the instantiation found in that class, `HN::N`, `HN::N::B` and `B2::m`, the first
// access as the second; before WP-6189 the first had none for the qualifier and named
// `B1::m`.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: member-qualifier-array-element-class.refs
struct B1 { int m(); };
struct B2 { int m(); };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};
template <class T> struct Twice {
  struct M : T {};
  static M s[2];
  int f() {
    return s->N::B::m()
         + s->N::B::m();
  }
};
template <class T> typename Twice<T>::M Twice<T>::s[2];
template <class T> struct Out { struct M : T {}; static M s[2]; };
template <class T> typename Out<T>::M Out<T>::s[2];
template <class T> int qualified() { return Out<T>::s->N::B::m(); }
int a = Twice<X>().f() + qualified<X>();
