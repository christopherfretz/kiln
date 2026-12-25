// [basic.lookup.qual.general]/2, [expr.ref]/2: in `s->N::B::m()` on an array `s` the
// object is an element, so `N` is looked up in the class of the elements, also if
// nothing has instantiated that class before the access. kiln called the function of the
// definition's `N` then (1), and the class's (2) as soon as something else had
// instantiated the class: the first test gave 12. clang 19 and 22 answer as here; g++ 14
// and 16.1 look nothing up again (11, and 1 for the others) (WP-6189).
//@ expect: run
//@ stdout: twice 22, declared 2 2 2, through 2 2 2 2, rows 2 2, outside 2 2, init 2
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};
// The same access twice.
template <class T> struct Twice {
  struct M : T {};
  static M s[2];
  int f() { int a = s->N::B::m(); int b = s->N::B::m(); return a * 10 + b; }
};
template <class T> typename Twice<T>::M Twice<T>::s[2];
// An array of unknown bound in the class.
template <class T> struct Unknown {
  struct M : T {};
  static M s[];
  int f() { return s->N::B::m(); }
};
template <class T> typename Unknown<T>::M Unknown<T>::s[2];
// The elements are of a specialization of another template.
template <class T> struct D : T {};
template <class T> struct Other {
  static D<T> s[2];
  int f() { return s->N::B::m(); }
};
template <class T> D<T> Other<T>::s[2];
template <class T> struct Inline {
  struct M : T {};
  inline static M s[2];
  int f() { return s->N::B::m(); }
};
// Through a reference and a pointer to the array, and in parentheses.
template <class T> struct Ref {
  struct M : T {};
  static M s[2];
  int f() { auto &p = s; return p->N::B::m(); }
};
template <class T> typename Ref<T>::M Ref<T>::s[2];
template <class T> struct RefWritten {
  struct M : T {};
  static M s[2];
  int f() { M (&p)[2] = s; return p->N::B::m(); }
};
template <class T> typename RefWritten<T>::M RefWritten<T>::s[2];
template <class T> struct Ptr {
  struct M : T {};
  static M s[2];
  int f() { M (*p)[2] = &s; return (*p)->N::B::m(); }
};
template <class T> typename Ptr<T>::M Ptr<T>::s[2];
template <class T> struct Paren {
  struct M : T {};
  static M s[2];
  int f() { return (s)->N::B::m(); }
};
template <class T> typename Paren<T>::M Paren<T>::s[2];
// A row of an array of arrays: `s[0]` instantiates `M` by itself, `*s` does not.
template <class T> struct Row {
  struct M : T {};
  static M s[2][2];
  int f() { return s[0]->N::B::m(); }
};
template <class T> typename Row<T>::M Row<T>::s[2][2];
template <class T> struct StarRow {
  struct M : T {};
  static M s[2][2];
  int f() { return (*s)->N::B::m(); }
};
template <class T> typename StarRow<T>::M StarRow<T>::s[2][2];
// From a function template: a qualified name, and a member of an object.
template <class T> struct Out { struct M : T {}; static M s[2]; };
template <class T> typename Out<T>::M Out<T>::s[2];
template <class T> int qualified() { return Out<T>::s->N::B::m(); }
template <class T> struct Out2 { struct M : T {}; static M s[2]; };
template <class T> typename Out2<T>::M Out2<T>::s[2];
template <class T> int member(Out2<T> &c) { return c.s->N::B::m(); }
// In a default member initializer.
template <class T> struct Init {
  struct M : T {};
  static M s[2];
  int k = s->N::B::m();
};
template <class T> typename Init<T>::M Init<T>::s[2];
int main() {
  Out2<X> o;
  printf("twice %d, declared %d %d %d, through %d %d %d %d, rows %d %d, outside %d %d, init %d\n",
         Twice<X>().f(), Unknown<X>().f(), Other<X>().f(), Inline<X>().f(), Ref<X>().f(),
         RefWritten<X>().f(), Ptr<X>().f(), Paren<X>().f(), Row<X>().f(), StarRow<X>().f(),
         qualified<X>(), member(o), Init<X>().k);
}
