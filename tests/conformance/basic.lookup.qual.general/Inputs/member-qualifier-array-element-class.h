// The templates of p3-member-qualifier-array-element-class-pch-run.cpp.
struct B1 { int m() { return 1; } };
namespace N { using B = B1; }
template <class T> struct Twice {
  struct M : T {};
  static M s[2];
  int f() { int a = s->N::B::m(); int b = s->N::B::m(); return a * 10 + b; }
};
template <class T> typename Twice<T>::M Twice<T>::s[2];
template <class T> struct Out { struct M : T {}; static M s[2]; };
template <class T> typename Out<T>::M Out<T>::s[2];
template <class T> int qualified() { return Out<T>::s->N::B::m(); }
